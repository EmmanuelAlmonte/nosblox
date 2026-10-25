use super::{
    MAX_INVITE_RESPONSE_TTL_SECS, MAX_INVITE_TTL_SECS, MAX_PRESENCE_TTL_SECS, MAX_REVOKE_TTL_SECS,
    MAX_SESSION_TTL_SECS, MAX_SIGNAL_CONTENT_BYTES,
};
use crate::{ErrorCode, Result, SocialError};
use serde::{Deserialize, Deserializer, Serialize};
use std::fmt;
use std::net::{IpAddr, Ipv4Addr};

/// Schema v1. Common fields are repeated to keep serde's unknown-field checks
/// strict without combining `flatten` with `deny_unknown_fields`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum SignalMessage {
    Presence {
        #[serde(deserialize_with = "version_one")]
        v: u8,
        id: String,
        sent_at: u64,
        expires_at: u64,
        state: PresenceState,
        #[serde(skip_serializing_if = "Option::is_none")]
        package_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        package_title: Option<String>,
    },
    Invite {
        #[serde(deserialize_with = "version_one")]
        v: u8,
        id: String,
        sent_at: u64,
        expires_at: u64,
        invite_id: String,
        package_id: String,
        package_version: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        package_sha256: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    InviteResponse {
        #[serde(deserialize_with = "version_one")]
        v: u8,
        id: String,
        sent_at: u64,
        expires_at: u64,
        invite_id: String,
        accept: bool,
    },
    Session {
        #[serde(deserialize_with = "version_one")]
        v: u8,
        id: String,
        sent_at: u64,
        expires_at: u64,
        invite_id: String,
        descriptor: SessionDescriptor,
    },
    Revoke {
        #[serde(deserialize_with = "version_one")]
        v: u8,
        id: String,
        sent_at: u64,
        expires_at: u64,
        invite_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PresenceState {
    Online,
    Playing,
    Away,
    Offline,
}

/// The descriptor in schema v1 has no separate `v` field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionDescriptor {
    pub session_id: String,
    pub package_id: String,
    pub package_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_version: Option<String>,
    pub join: Join,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Join {
    GameLink {
        value: String,
    },
    Address {
        host: String,
        port: u16,
    },
    PortLobby {
        host: String,
        port: u16,
        code: String,
        protocol: u16,
        rev: String,
        prepared: String,
    },
}

// Derived Debug on SessionDescriptor and SignalMessage delegates here, so the
// session's admission secret stays redacted even in nested diagnostic output.
impl fmt::Debug for Join {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::GameLink { value } => f.debug_struct("GameLink").field("value", value).finish(),
            Self::Address { host, port } => f
                .debug_struct("Address")
                .field("host", host)
                .field("port", port)
                .finish(),
            Self::PortLobby {
                host,
                port,
                protocol,
                rev,
                prepared,
                ..
            } => f
                .debug_struct("PortLobby")
                .field("host", host)
                .field("port", port)
                .field("code", &"[REDACTED]")
                .field("protocol", protocol)
                .field("rev", rev)
                .field("prepared", prepared)
                .finish(),
        }
    }
}

fn version_one<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<u8, D::Error> {
    let v = u8::deserialize(deserializer)?;
    if v == 1 {
        Ok(v)
    } else {
        Err(serde::de::Error::custom("Unsupported signaling version."))
    }
}

pub(super) fn invalid(message: &'static str) -> SocialError {
    SocialError::new(ErrorCode::SignalInvalid, message)
}

impl SignalMessage {
    fn common(&self) -> (u8, &str, u64, u64) {
        match self {
            Self::Presence {
                v,
                id,
                sent_at,
                expires_at,
                ..
            }
            | Self::Invite {
                v,
                id,
                sent_at,
                expires_at,
                ..
            }
            | Self::InviteResponse {
                v,
                id,
                sent_at,
                expires_at,
                ..
            }
            | Self::Session {
                v,
                id,
                sent_at,
                expires_at,
                ..
            }
            | Self::Revoke {
                v,
                id,
                sent_at,
                expires_at,
                ..
            } => (*v, id, *sent_at, *expires_at),
        }
    }

    pub fn id(&self) -> &str {
        self.common().1
    }
    pub fn sent_at(&self) -> u64 {
        self.common().2
    }
    pub fn expires_at(&self) -> u64 {
        self.common().3
    }

    pub fn max_ttl_secs(&self) -> u64 {
        match self {
            Self::Presence { .. } => MAX_PRESENCE_TTL_SECS,
            Self::Invite { .. } => MAX_INVITE_TTL_SECS,
            Self::InviteResponse { .. } => MAX_INVITE_RESPONSE_TTL_SECS,
            Self::Session { .. } => MAX_SESSION_TTL_SECS,
            Self::Revoke { .. } => MAX_REVOKE_TTL_SECS,
        }
    }

    /// Validate schema limits, including the serialized UTF-8 content size.
    /// Freshness and follow consent are inbox policy, not outgoing validation.
    pub fn validate(&self) -> Result<()> {
        let (v, id, sent_at, expires_at) = self.common();
        if v != 1 {
            return Err(invalid("Unsupported signaling version."));
        }
        validate_id(id)?;
        let ttl = expires_at
            .checked_sub(sent_at)
            .filter(|ttl| *ttl > 0)
            .ok_or_else(|| invalid("Expiration must be after the send time."))?;
        if ttl > self.max_ttl_secs() {
            return Err(invalid(
                "The signaling lifetime exceeds this message type's limit.",
            ));
        }
        match self {
            Self::Presence {
                package_id,
                package_title,
                ..
            } => {
                if let Some(value) = package_id {
                    // Conservatively apply the presence row's 64-character
                    // parenthetical to both optional package text fields.
                    validate_text(value, Some(64))?;
                }
                if let Some(value) = package_title {
                    validate_text(value, Some(64))?;
                }
            }
            Self::Invite {
                invite_id,
                package_id,
                package_version,
                package_sha256,
                note,
                ..
            } => {
                validate_id(invite_id)?;
                validate_package(package_id, package_version, package_sha256.as_deref())?;
                if let Some(value) = note {
                    validate_text(value, Some(140))?;
                }
            }
            Self::InviteResponse { invite_id, .. } => validate_id(invite_id)?,
            Self::Session {
                invite_id,
                descriptor,
                ..
            } => {
                validate_id(invite_id)?;
                descriptor.validate()?;
            }
            Self::Revoke {
                invite_id, reason, ..
            } => {
                validate_id(invite_id)?;
                if let Some(value) = reason {
                    validate_text(value, Some(140))?;
                }
            }
        }
        let content = serde_json::to_vec(self)
            .map_err(|_| invalid("The signaling message could not be encoded."))?;
        if content.len() > MAX_SIGNAL_CONTENT_BYTES {
            return Err(invalid("The signaling content exceeds 8 KiB."));
        }
        Ok(())
    }
}

impl SessionDescriptor {
    pub fn validate(&self) -> Result<()> {
        validate_id(&self.session_id)?;
        validate_package(
            &self.package_id,
            &self.package_version,
            self.package_sha256.as_deref(),
        )?;
        if let Some(value) = &self.game_version {
            validate_text(value, None)?;
        }
        self.join.validate()
    }
}

impl Join {
    pub fn validate(&self) -> Result<()> {
        match self {
            Self::GameLink { value } => validate_text(value, Some(512)),
            Self::Address { host, port } => {
                validate_text(host, Some(253))?;
                if *port == 0 {
                    return Err(invalid("The join port must be between 1 and 65535."));
                }
                if !valid_host(host) {
                    return Err(invalid("The join host must be an IP literal or DNS name."));
                }
                Ok(())
            }
            Self::PortLobby {
                host,
                port,
                code,
                protocol,
                rev,
                prepared,
            } => {
                if !host.parse::<Ipv4Addr>().is_ok_and(|ip| ip.is_private()) {
                    return Err(invalid(
                        "The port lobby host must be an RFC1918 IPv4 literal.",
                    ));
                }
                if *port == 0 {
                    return Err(invalid("The join port must be between 1 and 65535."));
                }
                if code.len() != 20
                    || !code
                        .bytes()
                        .all(|b| b"0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(&b))
                {
                    return Err(invalid(
                        "The port lobby code must be 20 canonical Crockford characters.",
                    ));
                }
                if *protocol == 0 {
                    return Err(invalid(
                        "The port lobby protocol must be between 1 and 65535.",
                    ));
                }
                if !lower_hex(rev, 40) {
                    return Err(invalid(
                        "The port lobby rev must be 40 lowercase hexadecimal characters.",
                    ));
                }
                if !lower_hex(prepared, 64) {
                    return Err(invalid(
                        "The port lobby prepared digest must be 64 lowercase hexadecimal characters.",
                    ));
                }
                Ok(())
            }
        }
    }
}

fn lower_hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn validate_id(value: &str) -> Result<()> {
    if value.len() != 32
        || !value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(invalid(
            "Signaling IDs must be 32 lowercase hexadecimal characters.",
        ));
    }
    Ok(())
}

fn validate_package(id: &str, version: &str, sha256: Option<&str>) -> Result<()> {
    validate_text(id, None)?;
    validate_text(version, None)?;
    if let Some(hash) = sha256
        && (hash.len() != 64
            || !hash
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
    {
        return Err(invalid(
            "The package hash must be 64 lowercase hexadecimal characters.",
        ));
    }
    Ok(())
}

fn validate_text(value: &str, max_chars: Option<usize>) -> Result<()> {
    if value.chars().any(char::is_control) {
        return Err(invalid(
            "Signaling text must not contain control characters.",
        ));
    }
    if max_chars.is_some_and(|max| value.chars().count() > max) {
        return Err(invalid(
            "A signaling text field exceeds its character limit.",
        ));
    }
    Ok(())
}

fn valid_host(host: &str) -> bool {
    if host.parse::<IpAddr>().is_ok() {
        return true;
    }
    // Ordinary ASCII DNS labels; a trailing root dot is allowed. URI syntax,
    // whitespace, empty labels and service-record underscores are not hosts.
    let name = host.strip_suffix('.').unwrap_or(host);
    !name.is_empty()
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && label
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_alphanumeric)
                && label
                    .as_bytes()
                    .last()
                    .is_some_and(u8::is_ascii_alphanumeric)
        })
}
