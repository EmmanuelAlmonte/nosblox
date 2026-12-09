//! Linux secrets stay wrapped under a random key held in the user's Secret Service.
use super::{SecretProtector, encode_hex};
use crate::{ErrorCode, Result, SocialError};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
};
use secret_service::{EncryptionType, blocking::SecretService};
use std::collections::HashMap;
use zeroize::Zeroizing;

const MARKER: &[u8] = b"nosblox-linux-1";
const WRAP_ID_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const KEY_LEN: usize = 32;

fn unavailable() -> SocialError {
    SocialError::new(
        ErrorCode::KeychainUnavailable,
        "Linux Secret Service is unavailable or locked. Unlock your desktop keyring and retry.",
    )
}

fn invalid() -> SocialError {
    SocialError::new(
        ErrorCode::ProtectFailed,
        "The Linux identity could not be unlocked.",
    )
}

fn randomness(out: &mut [u8]) -> Result<()> {
    getrandom::fill(out).map_err(|_| {
        SocialError::new(
            ErrorCode::ProtectFailed,
            "Secure randomness is unavailable.",
        )
    })
}

fn attributes(id: &str) -> HashMap<&str, &str> {
    HashMap::from([("application", "nosblox"), ("identity-wrap-v1", id)])
}

fn cipher(key: &[u8]) -> Result<XChaCha20Poly1305> {
    XChaCha20Poly1305::new_from_slice(key).map_err(|_| invalid())
}

pub(super) struct LinuxProtector;

impl SecretProtector for LinuxProtector {
    fn protect(&self, plain: &[u8]) -> Result<Vec<u8>> {
        let mut key = Zeroizing::new([0u8; KEY_LEN]);
        let mut id = [0u8; WRAP_ID_LEN];
        let mut nonce = [0u8; NONCE_LEN];
        randomness(&mut key[..])?;
        randomness(&mut id)?;
        randomness(&mut nonce)?;
        let mut blob = MARKER.to_vec();
        blob.extend_from_slice(&id);
        let sealed = cipher(&key[..])?
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: plain,
                    aad: &blob,
                },
            )
            .map_err(|_| invalid())?;

        let service = SecretService::connect(EncryptionType::Dh).map_err(|_| unavailable())?;
        let collection = service
            .get_default_collection()
            .map_err(|_| unavailable())?;
        if collection.is_locked().map_err(|_| unavailable())? {
            return Err(unavailable());
        }
        // A fresh immutable item cannot overwrite another process's wrapping key.
        // An interrupted save may leave a random wrapping key, never the identity itself.
        collection
            .create_item(
                "NosBlox identity wrapping key",
                attributes(&encode_hex(&id)),
                &key[..],
                false,
                "application/octet-stream",
            )
            .map_err(|_| unavailable())?;
        blob.extend_from_slice(&nonce);
        blob.extend_from_slice(&sealed);
        Ok(blob)
    }

    fn unprotect(&self, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        let tail = blob.strip_prefix(MARKER).ok_or_else(invalid)?;
        let (id, tail) = tail.split_at_checked(WRAP_ID_LEN).ok_or_else(invalid)?;
        let (nonce, sealed) = tail.split_at_checked(NONCE_LEN).ok_or_else(invalid)?;
        if sealed.len() < 16 {
            return Err(invalid());
        }
        let service = SecretService::connect(EncryptionType::Dh).map_err(|_| unavailable())?;
        let mut items = service
            .search_items(attributes(&encode_hex(id)))
            .map_err(|_| unavailable())?;
        if !items.locked.is_empty() {
            return Err(unavailable());
        }
        if items.unlocked.len() != 1 {
            return Err(invalid());
        }
        let item = items.unlocked.pop().ok_or_else(invalid)?;
        let key = Zeroizing::new(item.get_secret().map_err(|_| unavailable())?);
        let plain = cipher(&key)?
            .decrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: sealed,
                    aad: &blob[..MARKER.len() + WRAP_ID_LEN],
                },
            )
            .map_err(|_| invalid())?;
        Ok(Zeroizing::new(plain))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_blobs_fail_without_contacting_the_keyring() {
        let error = LinuxProtector
            .unprotect(b"no secret service needed")
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::ProtectFailed);
    }

    #[test]
    #[ignore = "requires a disposable Secret Service session"]
    fn isolated_secret_service_round_trip() {
        let plain = [42u8; KEY_LEN];
        let blob = LinuxProtector.protect(&plain).unwrap();
        assert!(!blob.windows(plain.len()).any(|window| window == plain));
        assert_eq!(&LinuxProtector.unprotect(&blob).unwrap()[..], &plain);

        let mut tampered = blob.clone();
        *tampered.last_mut().unwrap() ^= 1;
        assert!(LinuxProtector.unprotect(&tampered).is_err());

        let id = encode_hex(&blob[MARKER.len()..MARKER.len() + WRAP_ID_LEN]);
        let service = SecretService::connect(EncryptionType::Dh).unwrap();
        let mut items = service.search_items(attributes(&id)).unwrap();
        let key = items.unlocked.pop().unwrap();
        key.delete().unwrap();
        assert!(LinuxProtector.unprotect(&blob).is_err());
    }
}
