//! Controller SDP stays separately encrypted for this seat. Only its ciphertext
//! goes into NIP-59; no seat key, ICE credential or game data enters this type.

#[path = "turn_broker.rs"]
mod turn_broker;
pub use turn_broker::{BrokerEndpoint, TurnCredentials};

use super::envelope::{open_rumor, seal_stored};
use super::message::invalid;
use super::{
    HostedInviteState, InviteBook, MAX_FUTURE_SKEW_SECS, MAX_SIGNAL_CONTENT_BYTES,
    ReceivedInviteState, Rejection,
};
use crate::Result;
use nostr::event::{Event, EventBuilder, FinalizeUnsignedEvent, Kind, Tag};
use nostr::key::{Keys, PublicKey, SecretKey};
use nostr::types::Timestamp;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

// Inner rumor only. Inbox's legacy decoder does not retain or apply this kind.
const INTERNET_KIND: u16 = 7471;
const SEAT_GRANT_KIND: u16 = 7472;
const MAX_SEAT_TTL: u64 = 900;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InternetRole {
    Offer,
    Answer,
}

/// One controller assignment. The controller's independent key is deliberately
/// not part of the routing record.
#[derive(PartialEq, Eq)]
pub struct InternetSeat {
    pub invite_id: String,
    pub package_id: String,
    pub session: String,
    pub slot: u8,
    pub expires_at: u64,
    pub host: PublicKey,
    pub guest: PublicKey,
}

/// Single-use incoming route for one accepted invite on one device. Keep the
/// same value until completion; creating a new route requires a new seat.
pub struct InternetRoute {
    seat: InternetSeat,
    accepted: bool,
    granted: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Frame {
    v: u8,
    invite_id: String,
    session: String,
    slot: u8,
    expires_at: u64,
    guest_signer: String,
    role: InternetRole,
    sealed: String,
}

/// Volatile key for the verified BO2 controller pipe only. This type is never
/// serializable, clonable or printable. Drop zeroizes the retained hex string.
pub struct SeatKey(Zeroizing<String>);

impl SeatKey {
    pub fn with_controller_hex<T>(&self, write: impl FnOnce(&str) -> T) -> T {
        write(&self.0)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Grant<'a> {
    v: u8,
    invite_id: &'a str,
    package_id: &'a str,
    session: &'a str,
    slot: u8,
    expires_at: u64,
    guest_signer: &'a str,
    key: &'a str,
}

fn lower_hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid_sealed(sealed: &str) -> bool {
    // 12-byte nonce + at least 1 byte of plaintext + 16-byte tag, all hex.
    (58..=MAX_SIGNAL_CONTENT_BYTES).contains(&sealed.len())
        && sealed.len().is_multiple_of(2)
        && lower_hex(sealed, sealed.len())
}

impl InternetRoute {
    pub fn new(seat: InternetSeat, now: u64) -> Result<Self> {
        if !lower_hex(&seat.invite_id, 32)
            || !lower_hex(&seat.session, 32)
            || seat.slot > 7
            || seat.host == seat.guest
            || !(1..=MAX_SEAT_TTL).contains(&seat.expires_at.saturating_sub(now))
        {
            return Err(invalid("The private internet seat is invalid."));
        }
        Ok(Self {
            seat,
            accepted: false,
            granted: false,
        })
    }

    pub(super) fn peers(&self, role: InternetRole) -> (PublicKey, PublicKey) {
        match role {
            InternetRole::Offer => (self.seat.guest, self.seat.host),
            InternetRole::Answer => (self.seat.host, self.seat.guest),
        }
    }

    pub(super) fn allowed(&self, book: &InviteBook, local: PublicKey, now: u64) -> bool {
        self.seat.expires_at > now
            && if local == self.seat.host {
                book.hosted.iter().any(|i| {
                    i.invite_id == self.seat.invite_id
                        && i.package_id == self.seat.package_id
                        && i.invitee == self.seat.guest
                        && i.expires_at >= self.seat.expires_at
                        && i.state == HostedInviteState::Accepted
                })
            } else if local == self.seat.guest {
                book.received.iter().any(|i| {
                    i.invite_id == self.seat.invite_id
                        && i.package_id == self.seat.package_id
                        && i.host == self.seat.host
                        && i.expires_at >= self.seat.expires_at
                        && i.state == ReceivedInviteState::Accepted
                })
            } else {
                false
            }
    }

    pub(super) fn grant_consumed(&self) -> bool {
        self.granted
    }

    pub(super) fn consumed(&self) -> bool {
        self.accepted
    }

    /// Issue a fresh seat key once, for the authenticated guest only. This
    /// creates a private envelope; it cannot publish, persist or start a child.
    pub fn issue_seat_grant(
        &mut self,
        book: &InviteBook,
        host: &Keys,
        now: u64,
    ) -> Result<(Event, SeatKey)> {
        if self.granted
            || host.public_key() != self.seat.host
            || !self.allowed(book, self.seat.host, now)
            || self.seat.expires_at.saturating_sub(now) > MAX_SEAT_TTL
        {
            return Err(invalid("The private seat grant is not authorized."));
        }
        // The same CSPRNG already used for invite IDs, but use the full fresh
        // secret here. It is never a Nostr identity and signs nothing.
        let key = SeatKey(Zeroizing::new(SecretKey::generate().to_secret_hex()));
        let guest_signer = self.seat.guest.to_hex();
        let body = key
            .with_controller_hex(|key| {
                serde_json::to_string(&Grant {
                    v: 1,
                    invite_id: &self.seat.invite_id,
                    package_id: &self.seat.package_id,
                    session: &self.seat.session,
                    slot: self.seat.slot,
                    expires_at: self.seat.expires_at,
                    guest_signer: &guest_signer,
                    key,
                })
            })
            .map_err(|_| invalid("The private seat grant could not be encoded."))?;
        if body.len() > MAX_SIGNAL_CONTENT_BYTES {
            return Err(invalid("The private seat grant exceeds 8 KiB."));
        }
        let rumor = EventBuilder::new(Kind::Custom(SEAT_GRANT_KIND), body)
            .custom_created_at(Timestamp::from_secs(now))
            .tag(Tag::public_key(self.seat.guest))
            .finalize_unsigned(self.seat.host);
        let wrap = seal_stored(host, &self.seat.guest, rumor)?;
        self.granted = true;
        Ok((wrap, key))
    }

    /// Authenticate a grant against the guest's pending assignment, accepted
    /// invite and time. Consume once without changing persistent invite state.
    pub fn open_seat_grant(
        &mut self,
        book: &InviteBook,
        guest: &Keys,
        wrap: &Event,
        now: u64,
    ) -> std::result::Result<SeatKey, Rejection> {
        if guest.public_key() != self.seat.guest {
            return Err(Rejection::RecipientMismatch);
        }
        if now >= self.seat.expires_at {
            return Err(Rejection::Expired);
        }
        if !self.allowed(book, self.seat.guest, now) {
            return Err(Rejection::SenderNotAllowed);
        }
        let (assigned, key) = receive_grant(guest, self.seat.host, wrap, now)?;
        if assigned != self.seat {
            return Err(Rejection::InvalidMessage);
        }
        if self.granted {
            return Err(Rejection::Duplicate);
        }
        self.granted = true;
        Ok(key)
    }

    pub fn assignment(&self) -> &InternetSeat {
        &self.seat
    }

    /// Initial guest rendezvous trusts only a locally accepted invite from the
    /// original host. No unauthenticated assignment field is supplied by a caller.
    pub(super) fn receive_assignment(
        invite: &super::ReceivedInvite,
        guest: &Keys,
        wrap: &Event,
        now: u64,
    ) -> std::result::Result<(Self, SeatKey), Rejection> {
        if invite.state != ReceivedInviteState::Accepted || invite.expires_at <= now {
            return Err(Rejection::SenderNotAllowed);
        }
        let (seat, key) = receive_grant(guest, invite.host, wrap, now)?;
        if seat.invite_id != invite.invite_id
            || seat.package_id != invite.package_id
            || seat.expires_at > invite.expires_at
        {
            return Err(Rejection::InvalidMessage);
        }
        let mut route = Self::new(seat, now).map_err(|_| Rejection::InvalidMessage)?;
        route.granted = true;
        Ok((route, key))
    }

    /// Wrap exactly one controller offer/answer for its authenticated peer.
    /// This method cannot publish it or advance the existing invite state.
    pub fn seal_frame(
        &self,
        book: &InviteBook,
        sender: &Keys,
        role: InternetRole,
        sealed: String,
        now: u64,
    ) -> Result<Event> {
        let (from, recipient) = self.peers(role);
        if sender.public_key() != from || !self.allowed(book, from, now) || !valid_sealed(&sealed) {
            return Err(invalid("The private internet frame is not authorized."));
        }
        let body = serde_json::to_string(&Frame {
            v: 1,
            invite_id: self.seat.invite_id.clone(),
            session: self.seat.session.clone(),
            slot: self.seat.slot,
            expires_at: self.seat.expires_at,
            guest_signer: self.seat.guest.to_hex(),
            role,
            sealed,
        })
        .map_err(|_| invalid("The private internet frame could not be encoded."))?;
        if body.len() > MAX_SIGNAL_CONTENT_BYTES {
            return Err(invalid("The private internet frame exceeds 8 KiB."));
        }
        let rumor = EventBuilder::new(Kind::Custom(INTERNET_KIND), body)
            .custom_created_at(Timestamp::from_secs(now))
            .tag(Tag::public_key(recipient))
            .finalize_unsigned(from);
        seal_stored(sender, &recipient, rumor)
    }

    /// Check the fresh invite book again at delivery. An accepted frame is
    /// returned once and is never added to the persistent invitation inbox.
    pub fn open_frame(
        &mut self,
        book: &InviteBook,
        recipient: &Keys,
        role: InternetRole,
        wrap: &Event,
        now: u64,
    ) -> std::result::Result<String, Rejection> {
        let (from, to) = self.peers(role);
        if recipient.public_key() != to {
            return Err(Rejection::RecipientMismatch);
        }
        if now >= self.seat.expires_at {
            return Err(Rejection::Expired);
        }
        if !self.allowed(book, to, now) {
            return Err(Rejection::SenderNotAllowed);
        }
        let (rumor, live_only) = open_rumor(recipient, wrap, Kind::Custom(INTERNET_KIND))?;
        if live_only {
            return Err(Rejection::NotForUs);
        }
        if rumor.pubkey != from {
            return Err(Rejection::SenderNotAllowed);
        }
        let sent_at = rumor.created_at.as_secs();
        if sent_at > now.saturating_add(MAX_FUTURE_SKEW_SECS) {
            return Err(Rejection::FutureMessage);
        }
        if !(1..=MAX_SEAT_TTL).contains(&self.seat.expires_at.saturating_sub(sent_at)) {
            return Err(Rejection::TtlTooLong);
        }
        let frame: Frame =
            serde_json::from_str(&rumor.content).map_err(|_| Rejection::InvalidMessage)?;
        if frame.v != 1
            || frame.invite_id != self.seat.invite_id
            || frame.session != self.seat.session
            || frame.slot != self.seat.slot
            || frame.expires_at != self.seat.expires_at
            || frame.guest_signer != self.seat.guest.to_hex()
            || frame.role != role
            || !valid_sealed(&frame.sealed)
        {
            return Err(Rejection::InvalidMessage);
        }
        if self.accepted {
            return Err(Rejection::Duplicate);
        }
        self.accepted = true;
        Ok(frame.sealed)
    }
}

fn receive_grant(
    guest: &Keys,
    expected_host: PublicKey,
    wrap: &Event,
    now: u64,
) -> std::result::Result<(InternetSeat, SeatKey), Rejection> {
    let (mut rumor, live_only) = open_rumor(guest, wrap, Kind::Custom(SEAT_GRANT_KIND))?;
    let contents = Zeroizing::new(std::mem::take(&mut rumor.content));
    if live_only {
        return Err(Rejection::NotForUs);
    }
    if rumor.pubkey != expected_host {
        return Err(Rejection::SenderNotAllowed);
    }
    let sent_at = rumor.created_at.as_secs();
    if sent_at > now.saturating_add(MAX_FUTURE_SKEW_SECS) {
        return Err(Rejection::FutureMessage);
    }
    let grant: Grant<'_> =
        serde_json::from_str(&contents).map_err(|_| Rejection::InvalidMessage)?;
    if grant.expires_at <= now {
        return Err(Rejection::Expired);
    }
    if !(1..=MAX_SEAT_TTL).contains(&grant.expires_at.saturating_sub(sent_at))
        || grant.expires_at.saturating_sub(now) > MAX_SEAT_TTL
    {
        return Err(Rejection::TtlTooLong);
    }
    if grant.v != 1
        || !lower_hex(grant.invite_id, 32)
        || !lower_hex(grant.session, 32)
        || grant.slot > 7
        || grant.guest_signer != guest.public_key().to_hex()
        || !lower_hex(grant.key, 64)
    {
        return Err(Rejection::InvalidMessage);
    }
    Ok((
        InternetSeat {
            invite_id: grant.invite_id.into(),
            package_id: grant.package_id.into(),
            session: grant.session.into(),
            slot: grant.slot,
            expires_at: grant.expires_at,
            host: expected_host,
            guest: guest.public_key(),
        },
        SeatKey(Zeroizing::new(grant.key.into())),
    ))
}
