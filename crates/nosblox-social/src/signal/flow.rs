//! Invite consent and package compatibility only: no transport, storage or launch.
//! Times come from callers. The sole randomness is for opaque correlation IDs.

use super::{
    MAX_INVITE_RESPONSE_TTL_SECS, MAX_INVITE_TTL_SECS, MAX_REVOKE_TTL_SECS, MAX_SESSION_TTL_SECS,
    SessionDescriptor, SignalMessage,
};
use nostr::key::{PublicKey, SecretKey};
use serde::{Deserialize, Deserializer, Serialize};
use std::fmt;
use zeroize::Zeroize;

pub const INVITE_CAPACITY: usize = 200;

/// Take 16 OS-random bytes from nostr 0.45.5's `SecretKey::generate` /
/// `to_secret_bytes`, avoiding another RNG dependency. This temporary key is
/// never an identity or signer. IDs have 128 bits and are lowercase hex.
pub fn new_id() -> String {
    let mut bytes = SecretKey::generate().to_secret_bytes();
    let mut id = String::with_capacity(32);
    for byte in bytes.iter().take(16) {
        for digit in [byte >> 4, byte & 15] {
            id.push(char::from(if digit < 10 {
                b'0' + digit
            } else {
                b'a' + digit - 10
            }));
        }
    }
    bytes.zeroize();
    id
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HostedInviteState {
    Invited,
    Accepted,
    SessionSent,
    Declined,
    Revoked,
    Expired,
}

impl HostedInviteState {
    fn terminal(self) -> bool {
        matches!(self, Self::Declined | Self::Revoked | Self::Expired)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HostedInvite {
    pub invite_id: String,
    #[serde(deserialize_with = "public_key_hex")]
    pub invitee: PublicKey,
    pub package_id: String,
    pub package_version: String,
    pub package_sha256: Option<String>,
    pub created_at: u64,
    pub expires_at: u64,
    pub state: HostedInviteState,
}

impl HostedInvite {
    fn expired(&self, now: u64) -> bool {
        self.state == HostedInviteState::Expired || now >= self.expires_at
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum ReceivedInviteState {
    Pending,
    Accepted,
    Joinable {
        descriptor: SessionDescriptor,
        session_expires_at: u64,
    },
    /// The guest joined this lobby (SL2, session-lifecycle.md section 6). It keeps the
    /// join details and the session's end time (`sessionExpiresAt`, the same field and
    /// value as `Joinable`'s). It is **live** while that time lies ahead and **ended**
    /// after it; see [`ReceivedInvite::joined_live`].
    ///
    /// Stored format: a `Joined` saved by a build before SL2 has no `sessionExpiresAt`.
    /// It still loads, with an end time of 0, and therefore reads as ended. A file that
    /// holds this new form is refused by such an older build (its `Joined` denies
    /// unknown fields, so it reports `SIGNAL_STATE_CORRUPT` and leaves the bytes alone),
    /// exactly as multiplayer-m3.md D8 describes for `port-lobby` (SL2 rule 5).
    Joined {
        descriptor: SessionDescriptor,
        #[serde(default)]
        session_expires_at: u64,
    },
    Declined,
    Revoked,
    Expired,
}

impl ReceivedInviteState {
    /// The join details this state holds (Joinable or Joined), whether or not they
    /// can still be used. Use [`ReceivedInvite::joinable_descriptor`] to ask that.
    pub fn descriptor(&self) -> Option<&SessionDescriptor> {
        match self {
            Self::Joinable { descriptor, .. } | Self::Joined { descriptor, .. } => Some(descriptor),
            _ => None,
        }
    }

    /// The session's end time of a Joinable or Joined state; 0 for a Joined stored
    /// by a build before SL2.
    pub fn session_expires_at(&self) -> Option<u64> {
        match self {
            Self::Joinable {
                session_expires_at, ..
            }
            | Self::Joined {
                session_expires_at, ..
            } => Some(*session_expires_at),
            _ => None,
        }
    }

    /// Final: nothing changes this state any more. A Joined is final only once its
    /// session ended (SL2 rule 1); a live Joined still takes a revoke or expiry.
    fn terminal(&self, now: u64) -> bool {
        match self {
            Self::Joined {
                session_expires_at, ..
            } => now >= *session_expires_at,
            Self::Declined | Self::Revoked | Self::Expired => true,
            Self::Pending | Self::Accepted | Self::Joinable { .. } => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReceivedInvite {
    pub invite_id: String,
    #[serde(deserialize_with = "public_key_hex")]
    pub host: PublicKey,
    pub package_id: String,
    pub package_version: String,
    pub package_sha256: Option<String>,
    pub note: Option<String>,
    pub expires_at: u64,
    #[serde(deserialize_with = "received_state")]
    pub state: ReceivedInviteState,
}

fn received_state<'de, D: Deserializer<'de>>(d: D) -> Result<ReceivedInviteState, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    // Serde's internally tagged unit variants otherwise discard extra fields,
    // even with deny_unknown_fields. Refuse them before that information is lost.
    if let Some(fields) = value.as_object()
        && matches!(
            fields.get("state").and_then(serde_json::Value::as_str),
            Some("pending" | "accepted" | "declined" | "revoked" | "expired")
        )
        && fields.len() != 1
    {
        return Err(serde::de::Error::custom(
            "This invite state cannot contain session fields.",
        ));
    }
    serde_json::from_value(value).map_err(serde::de::Error::custom)
}

impl ReceivedInvite {
    /// SL2 rule 1: a Joined invite whose session's end time lies ahead (`now <
    /// sessionExpiresAt`). Live Joined is not final: its slot is kept, a host's revoke
    /// makes it Revoked and invite expiry makes it Expired. Once the session ended the
    /// Joined is final history: kept as Joined, slot reusable, revoke refused.
    ///
    /// This is history, not location: whether the game window is in that lobby is
    /// only ever answered by `port-status` (SL2 rule 6, SL4).
    pub fn joined_live(&self, now: u64) -> bool {
        matches!(
            self.state,
            ReceivedInviteState::Joined { session_expires_at, .. } if now < session_expires_at
        )
    }

    /// Final at `now`: no message or local action changes this entry any more, and
    /// its slot may be reused for a new invite (also true once it is expired).
    pub fn is_final(&self, now: u64) -> bool {
        self.state.terminal(now)
    }

    /// The join details when this invite can be joined at `now`, under the invite
    /// book's own checks: a Joinable invite, or a live Joined one (SL2 rule 2), that
    /// has not expired. Exactly the cases where [`InviteBook::mark_joined`] succeeds.
    /// Correct with or without a prior [`InviteBook::expire`]. The caller still owns
    /// the checks the book cannot know: the package and build, and whether a newer
    /// invite from the same host replaced this one.
    pub fn joinable_descriptor(&self, now: u64) -> Option<&SessionDescriptor> {
        if self.expired(now) {
            return None;
        }
        match &self.state {
            ReceivedInviteState::Joinable { descriptor, .. } => Some(descriptor),
            ReceivedInviteState::Joined { descriptor, .. } if self.joined_live(now) => {
                Some(descriptor)
            }
            _ => None,
        }
    }

    /// Joinable uses the session's end time as its deadline (it replaces the
    /// invitation deadline). Joined keeps the invite's own deadline, as before SL2:
    /// `apply_incoming` caps every session at the invite's expiry, so on that path a
    /// Joined session always ends first and the entry stays Joined (ended). Only an
    /// entry whose session outlives its invite (not produced by this book) meets
    /// invite expiry while live, and `expire` then makes it Expired.
    fn expired(&self, now: u64) -> bool {
        let expires_at = match &self.state {
            ReceivedInviteState::Joinable {
                session_expires_at, ..
            } => *session_expires_at,
            _ => self.expires_at,
        };
        self.state == ReceivedInviteState::Expired || now >= expires_at
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PendingRevocation {
    #[serde(deserialize_with = "public_key_hex")]
    pub host: PublicKey,
    pub invite_id: String,
    pub keep_until: u64,
}

/// Separate 200-entry limits; invite insertions may reclaim one terminal or
/// expired slot. Pending revocations never evict. Refusals never change state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InviteBook {
    #[serde(deserialize_with = "hosted_entries")]
    pub hosted: Vec<HostedInvite>,
    #[serde(deserialize_with = "received_entries")]
    pub received: Vec<ReceivedInvite>,
    #[serde(default, deserialize_with = "pending_revocation_entries")]
    pub pending_revocations: Vec<PendingRevocation>,
}

fn public_key_hex<'de, D: Deserializer<'de>>(d: D) -> Result<PublicKey, D::Error> {
    let value = String::deserialize(d)?;
    // Unlike the SDK's generic key parser, saved books accept hex only.
    PublicKey::from_hex(&value).map_err(serde::de::Error::custom)
}

fn pending_revocation_entries<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Vec<PendingRevocation>, D::Error> {
    let entries = Vec::<PendingRevocation>::deserialize(d)?;
    if entries.len() > INVITE_CAPACITY
        || entries.iter().enumerate().any(|(i, entry)| {
            entries
                .iter()
                .take(i)
                .any(|other| other.host == entry.host && other.invite_id == entry.invite_id)
        })
    {
        return Err(serde::de::Error::custom(
            "Pending revocations exceed capacity or repeat a host/invite pair.",
        ));
    }
    Ok(entries)
}

fn hosted_entries<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<HostedInvite>, D::Error> {
    let entries = Vec::<HostedInvite>::deserialize(d)?;
    if entries.len() > INVITE_CAPACITY
        || entries.iter().enumerate().any(|(i, entry)| {
            entries
                .iter()
                .take(i)
                .any(|other| other.invite_id == entry.invite_id)
        })
    {
        return Err(serde::de::Error::custom(
            "Hosted invite state exceeds capacity or repeats an invite ID.",
        ));
    }
    Ok(entries)
}

fn received_entries<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<ReceivedInvite>, D::Error> {
    let entries = Vec::<ReceivedInvite>::deserialize(d)?;
    if entries.len() > INVITE_CAPACITY
        || entries.iter().enumerate().any(|(i, entry)| {
            entries
                .iter()
                .take(i)
                .any(|other| other.host == entry.host && other.invite_id == entry.invite_id)
        })
    {
        return Err(serde::de::Error::custom(
            "Received invite state exceeds capacity or repeats a host/invite pair.",
        ));
    }
    Ok(entries)
}

#[derive(Debug, Clone, PartialEq, Eq)]
// PortLobby enlarges ReceivedInvite. Keep this short-lived result inline to
// preserve the existing public transition API instead of boxing its payload.
#[allow(clippy::large_enum_variant)]
pub enum Transition {
    Hosted(HostedInvite),
    Received(ReceivedInvite),
    PendingRevocation(PendingRevocation),
    Noop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowError {
    NotFound,
    NotAllowed,
    PackageMismatch,
    Expired,
    TooMany,
    NotFlowMessage,
    Invalid,
}

impl fmt::Display for FlowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (code, message) = match self {
            Self::NotFound => ("FLOW_NOT_FOUND", "The invite was not found."),
            Self::NotAllowed => (
                "FLOW_NOT_ALLOWED",
                "This sender or action is not allowed for this invite state.",
            ),
            Self::PackageMismatch => (
                "FLOW_PACKAGE_MISMATCH",
                "The session package does not match the invite.",
            ),
            Self::Expired => ("FLOW_EXPIRED", "The invite or message has expired."),
            Self::TooMany => ("FLOW_TOO_MANY", "The invite list has no available space."),
            Self::NotFlowMessage => (
                "FLOW_NOT_FLOW_MESSAGE",
                "Presence is not an invite flow message.",
            ),
            Self::Invalid => (
                "FLOW_INVALID",
                "The message or expiration does not meet the signaling rules.",
            ),
        };
        write!(f, "{code}: {message}")
    }
}

impl std::error::Error for FlowError {}

fn expiration(now: u64, ttl_secs: u64) -> Result<u64, FlowError> {
    now.checked_add(ttl_secs).ok_or(FlowError::Invalid)
}

fn validated(message: SignalMessage) -> Result<SignalMessage, FlowError> {
    message.validate().map_err(|_| FlowError::Invalid)?;
    Ok(message)
}

fn matching_package(
    id: &str,
    version: &str,
    sha256: Option<&str>,
    descriptor: &SessionDescriptor,
) -> Result<(), FlowError> {
    if id != descriptor.package_id
        || version != descriptor.package_version
        || sha256.is_some_and(|hash| Some(hash) != descriptor.package_sha256.as_deref())
    {
        return Err(FlowError::PackageMismatch);
    }
    Ok(())
}

/// Preflight eviction: do not remove anything until every fallible check passes.
fn slot<T>(entries: &[T], reclaimable: impl Fn(&T) -> bool) -> Result<Option<usize>, FlowError> {
    if entries.len() < INVITE_CAPACITY {
        Ok(None)
    } else if entries.len() == INVITE_CAPACITY {
        entries
            .iter()
            .position(reclaimable)
            .map(Some)
            .ok_or(FlowError::TooMany)
    } else {
        Err(FlowError::TooMany)
    }
}

impl InviteBook {
    /// Reuse wire validators for saved fields, including content byte limits.
    /// Received entries do not retain send time; a one-second lifetime checks
    /// their schema without inventing a historical timestamp.
    pub(super) fn validate(&self) -> Result<(), FlowError> {
        if self.hosted.len() > INVITE_CAPACITY
            || self.received.len() > INVITE_CAPACITY
            || self.pending_revocations.len() > INVITE_CAPACITY
        {
            return Err(FlowError::Invalid);
        }
        for (i, entry) in self.hosted.iter().enumerate() {
            if self.hosted[..i]
                .iter()
                .any(|other| other.invitee == entry.invitee && other.invite_id == entry.invite_id)
            {
                return Err(FlowError::Invalid);
            }
            validated(SignalMessage::Invite {
                v: 1,
                id: entry.invite_id.clone(),
                sent_at: entry.created_at,
                expires_at: entry.expires_at,
                invite_id: entry.invite_id.clone(),
                package_id: entry.package_id.clone(),
                package_version: entry.package_version.clone(),
                package_sha256: entry.package_sha256.clone(),
                note: None,
            })?;
        }
        for (i, entry) in self.received.iter().enumerate() {
            if self.received[..i]
                .iter()
                .any(|other| other.host == entry.host && other.invite_id == entry.invite_id)
            {
                return Err(FlowError::Invalid);
            }
            validated(SignalMessage::Invite {
                v: 1,
                id: entry.invite_id.clone(),
                sent_at: entry.expires_at.checked_sub(1).ok_or(FlowError::Invalid)?,
                expires_at: entry.expires_at,
                invite_id: entry.invite_id.clone(),
                package_id: entry.package_id.clone(),
                package_version: entry.package_version.clone(),
                package_sha256: entry.package_sha256.clone(),
                note: entry.note.clone(),
            })?;
            let (descriptor, expires_at) = match &entry.state {
                ReceivedInviteState::Joinable {
                    descriptor,
                    session_expires_at,
                } => (descriptor, *session_expires_at),
                // A Joined from before SL2 has end time 0: validate it with the
                // one-second lifetime used for it before.
                ReceivedInviteState::Joined {
                    descriptor,
                    session_expires_at,
                } => (descriptor, (*session_expires_at).max(1)),
                _ => continue,
            };
            validated(SignalMessage::Session {
                v: 1,
                id: entry.invite_id.clone(),
                sent_at: expires_at.checked_sub(1).ok_or(FlowError::Invalid)?,
                expires_at,
                invite_id: entry.invite_id.clone(),
                descriptor: descriptor.clone(),
            })?;
            matching_package(
                &entry.package_id,
                &entry.package_version,
                entry.package_sha256.as_deref(),
                descriptor,
            )?;
        }
        for (i, entry) in self.pending_revocations.iter().enumerate() {
            if self.pending_revocations[..i]
                .iter()
                .any(|other| other.host == entry.host && other.invite_id == entry.invite_id)
                || self
                    .received
                    .iter()
                    .any(|other| other.host == entry.host && other.invite_id == entry.invite_id)
            {
                return Err(FlowError::Invalid);
            }
            validated(SignalMessage::Revoke {
                v: 1,
                id: entry.invite_id.clone(),
                sent_at: entry
                    .keep_until
                    .checked_sub(MAX_INVITE_TTL_SECS)
                    .ok_or(FlowError::Invalid)?,
                expires_at: entry.keep_until,
                invite_id: entry.invite_id.clone(),
                reason: None,
            })?;
        }
        Ok(())
    }

    /// Mutates only after the outgoing message is valid. Follow-up messages
    /// retain this invite ID; each message ID and each new session ID is fresh.
    #[allow(clippy::too_many_arguments)] // The typed invite schema is the public operation.
    pub fn create_invite(
        &mut self,
        invitee: PublicKey,
        package_id: String,
        package_version: String,
        package_sha256: Option<String>,
        note: Option<String>,
        ttl_secs: u64,
        now: u64,
    ) -> Result<(SignalMessage, HostedInvite), FlowError> {
        let invite_id = new_id();
        let expires_at = expiration(now, ttl_secs)?;
        let message = validated(SignalMessage::Invite {
            v: 1,
            id: new_id(),
            sent_at: now,
            expires_at,
            invite_id: invite_id.clone(),
            package_id: package_id.clone(),
            package_version: package_version.clone(),
            package_sha256: package_sha256.clone(),
            note,
        })?;
        let reclaim = slot(&self.hosted, |entry| {
            entry.state.terminal() || entry.expired(now)
        })?;
        let entry = HostedInvite {
            invite_id,
            invitee,
            package_id,
            package_version,
            package_sha256,
            created_at: now,
            expires_at,
            state: HostedInviteState::Invited,
        };
        if let Some(index) = reclaim {
            self.hosted.remove(index);
        }
        self.hosted.push(entry.clone());
        Ok((message, entry))
    }

    fn hosted_mut(&mut self, invite_id: &str, now: u64) -> Result<&mut HostedInvite, FlowError> {
        let entry = self
            .hosted
            .iter_mut()
            .find(|entry| entry.invite_id == invite_id)
            .ok_or(FlowError::NotFound)?;
        if entry.expired(now) {
            return Err(FlowError::Expired);
        }
        Ok(entry)
    }

    /// The supplied descriptor's session ID is replaced with a fresh flow ID.
    pub fn send_session(
        &mut self,
        invite_id: &str,
        mut descriptor: SessionDescriptor,
        now: u64,
    ) -> Result<(SignalMessage, HostedInvite), FlowError> {
        let entry = self.hosted_mut(invite_id, now)?;
        if entry.state != HostedInviteState::Accepted {
            return Err(FlowError::NotAllowed);
        }
        matching_package(
            &entry.package_id,
            &entry.package_version,
            entry.package_sha256.as_deref(),
            &descriptor,
        )?;
        descriptor.session_id = new_id();
        // The host can revoke only until the invite expires, so the session
        // must not outlive it: the guest's joinable window ends no later.
        let expires_at = expiration(now, MAX_SESSION_TTL_SECS)?.min(entry.expires_at);
        let message = validated(SignalMessage::Session {
            v: 1,
            id: new_id(),
            sent_at: now,
            expires_at,
            invite_id: invite_id.to_owned(),
            descriptor,
        })?;
        entry.state = HostedInviteState::SessionSent;
        Ok((message, entry.clone()))
    }

    pub fn revoke(
        &mut self,
        invite_id: &str,
        reason: Option<String>,
        now: u64,
    ) -> Result<(SignalMessage, HostedInvite), FlowError> {
        let entry = self.hosted_mut(invite_id, now)?;
        if entry.state.terminal() {
            return Err(FlowError::NotAllowed);
        }
        let message = validated(SignalMessage::Revoke {
            v: 1,
            id: new_id(),
            sent_at: now,
            expires_at: expiration(now, MAX_REVOKE_TTL_SECS)?,
            invite_id: invite_id.to_owned(),
            reason,
        })?;
        entry.state = HostedInviteState::Revoked;
        Ok((message, entry.clone()))
    }

    /// Local operations take only an invite ID, so refuse ambiguity across hosts
    /// instead of choosing one contact's invite by vector order.
    fn received_mut(&mut self, invite_id: &str) -> Result<&mut ReceivedInvite, FlowError> {
        let mut matches = self
            .received
            .iter_mut()
            .filter(|entry| entry.invite_id == invite_id);
        let entry = matches.next().ok_or(FlowError::NotFound)?;
        if matches.next().is_some() {
            return Err(FlowError::NotAllowed);
        }
        Ok(entry)
    }

    pub fn accept(
        &mut self,
        invite_id: &str,
        now: u64,
    ) -> Result<(SignalMessage, ReceivedInvite), FlowError> {
        self.respond(invite_id, true, now)
    }

    pub fn decline(
        &mut self,
        invite_id: &str,
        now: u64,
    ) -> Result<(SignalMessage, ReceivedInvite), FlowError> {
        self.respond(invite_id, false, now)
    }

    fn respond(
        &mut self,
        invite_id: &str,
        accept: bool,
        now: u64,
    ) -> Result<(SignalMessage, ReceivedInvite), FlowError> {
        let entry = self.received_mut(invite_id)?;
        if entry.expired(now) {
            return Err(FlowError::Expired);
        }
        if entry.state != ReceivedInviteState::Pending {
            return Err(FlowError::NotAllowed);
        }
        let message = validated(SignalMessage::InviteResponse {
            v: 1,
            id: new_id(),
            sent_at: now,
            expires_at: expiration(now, MAX_INVITE_RESPONSE_TTL_SECS)?,
            invite_id: invite_id.to_owned(),
            accept,
        })?;
        entry.state = if accept {
            ReceivedInviteState::Accepted
        } else {
            ReceivedInviteState::Declined
        };
        Ok((message, entry.clone()))
    }

    /// Local bookkeeping only, never a launch. Explicit time refuses an expired
    /// session even when the caller has not yet run `expire`. Allowed from Joinable
    /// and, unchanged and successful, from a live Joined (SL2 rule 2: joining again
    /// from the same invite). An ended Joined and every other state are refused.
    pub fn mark_joined(&mut self, invite_id: &str, now: u64) -> Result<ReceivedInvite, FlowError> {
        let entry = self.received_mut(invite_id)?;
        if entry.expired(now) {
            return Err(FlowError::Expired);
        }
        if entry.joined_live(now) {
            return Ok(entry.clone());
        }
        let ReceivedInviteState::Joinable {
            descriptor,
            session_expires_at,
        } = &entry.state
        else {
            return Err(FlowError::NotAllowed);
        };
        entry.state = ReceivedInviteState::Joined {
            descriptor: descriptor.clone(),
            session_expires_at: *session_expires_at,
        };
        Ok(entry.clone())
    }

    /// Sender authentication and follow consent belong to S1's inbox. Schema,
    /// message expiry, invite identity, consent and package checks still happen
    /// here. A refused message never changes even an expired entry's state.
    pub fn apply_incoming(
        &mut self,
        sender: PublicKey,
        message: &SignalMessage,
        now: u64,
    ) -> Result<Transition, FlowError> {
        if matches!(message, SignalMessage::Presence { .. }) {
            return Err(FlowError::NotFlowMessage);
        }
        message.validate().map_err(|_| FlowError::Invalid)?;
        if now >= message.expires_at() {
            return Err(FlowError::Expired);
        }
        match message {
            SignalMessage::Invite {
                invite_id,
                package_id,
                package_version,
                package_sha256,
                note,
                expires_at,
                ..
            } => {
                if let Some(entry) = self
                    .received
                    .iter()
                    .find(|entry| entry.host == sender && entry.invite_id == *invite_id)
                {
                    return if entry.expired(now) {
                        Err(FlowError::Expired)
                    } else {
                        Ok(Transition::Noop)
                    };
                }
                let reclaim = slot(&self.received, |entry| {
                    entry.state.terminal(now) || entry.expired(now)
                })?;
                let revoked = self
                    .pending_revocations
                    .iter()
                    .position(|entry| entry.host == sender && entry.invite_id == *invite_id);
                let is_revoked =
                    revoked.is_some_and(|i| self.pending_revocations[i].keep_until > now);
                let entry = ReceivedInvite {
                    invite_id: invite_id.clone(),
                    host: sender,
                    package_id: package_id.clone(),
                    package_version: package_version.clone(),
                    package_sha256: package_sha256.clone(),
                    note: note.clone(),
                    expires_at: *expires_at,
                    state: if is_revoked {
                        ReceivedInviteState::Revoked
                    } else {
                        ReceivedInviteState::Pending
                    },
                };
                if let Some(index) = reclaim {
                    self.received.remove(index);
                }
                self.received.push(entry.clone());
                if let Some(index) = revoked {
                    self.pending_revocations.remove(index);
                }
                Ok(Transition::Received(entry))
            }
            SignalMessage::InviteResponse {
                invite_id, accept, ..
            } => {
                let entry = self
                    .hosted
                    .iter_mut()
                    .find(|entry| entry.invite_id == *invite_id && entry.invitee == sender)
                    .ok_or(FlowError::NotAllowed)?;
                if entry.expired(now) {
                    return Err(FlowError::Expired);
                }
                if entry.state != HostedInviteState::Invited {
                    return Err(FlowError::NotAllowed);
                }
                entry.state = if *accept {
                    HostedInviteState::Accepted
                } else {
                    HostedInviteState::Declined
                };
                Ok(Transition::Hosted(entry.clone()))
            }
            SignalMessage::Session {
                invite_id,
                descriptor,
                expires_at,
                ..
            } => {
                let entry = self
                    .received
                    .iter_mut()
                    .find(|entry| entry.invite_id == *invite_id && entry.host == sender)
                    .ok_or(FlowError::NotAllowed)?;
                if entry.expired(now) {
                    return Err(FlowError::Expired);
                }
                // Join details are taken once, from Accepted only. A second Session
                // for a Joinable or a live Joined invite is refused and changes
                // nothing (SL2): the host sends details once per invite (a new
                // lobby comes with a new invite), and a repeat must not redirect a
                // guest's Join to another address. The refusal is not retried.
                if entry.state != ReceivedInviteState::Accepted {
                    return Err(FlowError::NotAllowed);
                }
                matching_package(
                    &entry.package_id,
                    &entry.package_version,
                    entry.package_sha256.as_deref(),
                    descriptor,
                )?;
                // A host's revoke ends with the invite. Cap sessions from
                // hosts that do not cap them, so revocation covers joining.
                entry.state = ReceivedInviteState::Joinable {
                    descriptor: descriptor.clone(),
                    session_expires_at: (*expires_at).min(entry.expires_at),
                };
                Ok(Transition::Received(entry.clone()))
            }
            SignalMessage::Revoke {
                invite_id, sent_at, ..
            } => {
                let entry = self
                    .received
                    .iter_mut()
                    .find(|entry| entry.invite_id == *invite_id && entry.host == sender);
                let Some(entry) = entry else {
                    let keep_until = expiration(*sent_at, MAX_INVITE_TTL_SECS)?;
                    if let Some(pending) = self
                        .pending_revocations
                        .iter_mut()
                        .find(|entry| entry.host == sender && entry.invite_id == *invite_id)
                    {
                        // A repeat that extends nothing changes nothing.
                        if keep_until <= pending.keep_until {
                            return Ok(Transition::Noop);
                        }
                        pending.keep_until = keep_until;
                        return Ok(Transition::PendingRevocation(pending.clone()));
                    }
                    // An invite arriving after keep_until would be expired anyway.
                    if keep_until <= now {
                        return Ok(Transition::Noop);
                    }
                    if self.pending_revocations.len() >= INVITE_CAPACITY {
                        // Reclaim only slots that have already lapsed; live ones are never evicted.
                        self.pending_revocations
                            .retain(|entry| entry.keep_until > now);
                    }
                    if self.pending_revocations.len() >= INVITE_CAPACITY {
                        return Err(FlowError::TooMany);
                    }
                    let pending = PendingRevocation {
                        host: sender,
                        invite_id: invite_id.clone(),
                        keep_until,
                    };
                    self.pending_revocations.push(pending.clone());
                    return Ok(Transition::PendingRevocation(pending));
                };
                if entry.expired(now) {
                    return Err(FlowError::Expired);
                }
                // A live Joined is not final: its lobby can still end (SL2 rule 1).
                if entry.state.terminal(now) {
                    return Err(FlowError::NotAllowed);
                }
                entry.state = ReceivedInviteState::Revoked;
                Ok(Transition::Received(entry.clone()))
            }
            SignalMessage::Presence { .. } => Err(FlowError::NotFlowMessage),
        }
    }

    /// Expiration is inclusive (`now >= expires_at`). Once Joinable, the
    /// session's expiration, never later than the invite's, replaces the
    /// invitation deadline. An ended Joined is final and stays Joined; a live
    /// Joined whose invite expired becomes Expired (SL2 rule 1).
    pub fn expire(&mut self, now: u64) -> usize {
        let mut changed = 0;
        let before = self.pending_revocations.len();
        self.pending_revocations
            .retain(|entry| entry.keep_until > now);
        changed += before - self.pending_revocations.len();
        for entry in &mut self.hosted {
            if !entry.state.terminal() && entry.expired(now) {
                entry.state = HostedInviteState::Expired;
                changed += 1;
            }
        }
        for entry in &mut self.received {
            if !entry.state.terminal(now) && entry.expired(now) {
                entry.state = ReceivedInviteState::Expired;
                changed += 1;
            }
        }
        changed
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InstalledPackage {
    pub package_id: String,
    pub version: String,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Compat {
    Ready,
    InstallRequired,
    UpdateRequired { installed: String, wanted: String },
    HashMismatch,
}

/// This result is advisory data, never permission to launch. A different
/// package ID needs installation. Hashes are compared only when both exist.
pub fn compat(descriptor: &SessionDescriptor, installed: Option<&InstalledPackage>) -> Compat {
    let Some(installed) = installed else {
        return Compat::InstallRequired;
    };
    if installed.package_id != descriptor.package_id {
        return Compat::InstallRequired;
    }
    if installed.version != descriptor.package_version {
        return Compat::UpdateRequired {
            installed: installed.version.clone(),
            wanted: descriptor.package_version.clone(),
        };
    }
    if let (Some(installed_hash), Some(wanted_hash)) =
        (&installed.sha256, &descriptor.package_sha256)
        && installed_hash != wanted_hash
    {
        return Compat::HashMismatch;
    }
    Compat::Ready
}
