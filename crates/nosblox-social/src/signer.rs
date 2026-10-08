//! Event signing for local and remote identities (task S1).

use crate::{ErrorCode, Result, SocialError};
use nostr::event::{AsyncSignEvent, Event, FinalizeEvent, UnsignedEvent};
use nostr::key::{AsyncGetPublicKey, Keys, PublicKey};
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
        let event = match self {
            Self::Local(keys) => unsigned.clone().finalize(keys).map_err(|_| {
                SocialError::new(ErrorCode::Internal, "The update could not be signed.")
            })?,
            Self::Remote(client) => client
                .sign_event_async(unsigned.clone())
                .await
                .map_err(crate::remote::map_error)?,
        };
        check_signed(owner, &unsigned, &event)?;
        Ok(event)
    }

    /// Remote only: confirms the signer still reports `expected` as the user key
    /// (`REMOTE_SIGNER_MISMATCH` otherwise). Local: always Ok.
    pub async fn confirm_user(&self, expected: PublicKey) -> Result<()> {
        if let Self::Remote(client) = self {
            let user = client
                .get_public_key_async()
                .await
                .map_err(crate::remote::map_error)?;
            if user != expected {
                return Err(mismatch());
            }
        }
        Ok(())
    }

    pub async fn shutdown(self) {
        if let Self::Remote(client) = self {
            client.as_ref().clone().shutdown().await;
        }
    }
}

fn mismatch() -> SocialError {
    SocialError::new(
        ErrorCode::RemoteSignerMismatch,
        "The signer returned a different identity or update. Reconnect your signer app.",
    )
}

fn check_signed(owner: PublicKey, unsigned: &UnsignedEvent, event: &Event) -> Result<()> {
    if event.pubkey != owner
        || event.pubkey != unsigned.pubkey
        || event.kind != unsigned.kind
        || event.content != unsigned.content
        || event.tags != unsigned.tags
        || event.created_at != unsigned.created_at
        || event.verify().is_err()
    {
        return Err(mismatch());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nostr::event::{EventBuilder, FinalizeUnsignedEvent, Kind, Tag};
    use nostr::types::Timestamp;

    fn request(keys: &Keys) -> UnsignedEvent {
        EventBuilder::new(Kind::ContactList, "original")
            .tag(Tag::parse(["x", "original"]).unwrap())
            .custom_created_at(Timestamp::from_secs(100))
            .finalize_unsigned(keys.public_key())
    }

    #[test]
    fn check_accepts_exact_event() {
        let keys = Keys::generate();
        let unsigned = request(&keys);
        let event = unsigned.clone().finalize(&keys).unwrap();
        check_signed(keys.public_key(), &unsigned, &event).unwrap();
    }

    #[test]
    fn check_rejects_wrong_pubkey() {
        let keys = Keys::generate();
        let unsigned = request(&keys);
        let other = Keys::generate();
        let event = request(&other).finalize(&other).unwrap();
        assert_eq!(
            check_signed(keys.public_key(), &unsigned, &event)
                .unwrap_err()
                .code,
            ErrorCode::RemoteSignerMismatch
        );
    }

    #[test]
    fn check_rejects_altered_content() {
        altered(|event| event.content = "changed".into());
    }

    #[test]
    fn check_rejects_altered_tags() {
        altered(|event| event.tags.push(Tag::parse(["x", "changed"]).unwrap()));
    }

    #[test]
    fn check_rejects_altered_created_at() {
        altered(|event| event.created_at = Timestamp::from_secs(101));
    }

    #[test]
    fn check_rejects_altered_kind() {
        altered(|event| event.kind = Kind::Metadata);
    }

    fn altered(change: impl FnOnce(&mut UnsignedEvent)) {
        let keys = Keys::generate();
        let unsigned = request(&keys);
        let mut modified = unsigned.clone();
        change(&mut modified);
        let event = modified.finalize(&keys).unwrap();
        assert!(event.verify().is_ok());
        assert_eq!(
            check_signed(keys.public_key(), &unsigned, &event)
                .unwrap_err()
                .code,
            ErrorCode::RemoteSignerMismatch
        );
    }

    #[test]
    fn check_rejects_bad_signature() {
        let keys = Keys::generate();
        let unsigned = request(&keys);
        let mut event = unsigned.clone().finalize(&keys).unwrap();
        let other = Keys::generate();
        event.sig = request(&other).finalize(&other).unwrap().sig;
        assert_eq!(
            check_signed(keys.public_key(), &unsigned, &event)
                .unwrap_err()
                .code,
            ErrorCode::RemoteSignerMismatch
        );
    }
}
