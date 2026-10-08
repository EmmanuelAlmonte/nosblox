//! Event signing for local and remote identities (task S1).
#![allow(unused_variables, dead_code)] // remove when implemented

use crate::Result;
use nostr::event::{Event, UnsignedEvent};
use nostr::key::{Keys, PublicKey};
use nostr_connect::client::NostrConnect;
use std::sync::Arc;

pub enum EventSigner {
    Local(Keys),
    Remote(Arc<NostrConnect>),
}

impl EventSigner {
    /// Signs `unsigned` and checks the result before returning it: signature
    /// verifies, `pubkey == owner`, and kind, content, tags and created_at equal
    /// the request. Anything else → `REMOTE_SIGNER_MISMATCH`. Remote errors map to
    /// `REMOTE_SIGNER_UNREACHABLE` (timeout) or `REMOTE_SIGNER_REJECTED` (refused).
    pub async fn sign(&self, owner: PublicKey, unsigned: UnsignedEvent) -> Result<Event> {
        todo!("S1")
    }

    /// Remote only: confirms the signer still reports `expected` as the user key
    /// (`REMOTE_SIGNER_MISMATCH` otherwise). Local: always Ok.
    pub async fn confirm_user(&self, expected: PublicKey) -> Result<()> {
        todo!("S1")
    }

    pub async fn shutdown(self) {
        todo!("S1")
    }
}
