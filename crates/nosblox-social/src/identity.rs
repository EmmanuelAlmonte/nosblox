//! Identity storage (task T1). Contract fixed by the coordinator; fill the bodies.
//!
//! File: `<data_dir>/identity.json`, written with `util::write_atomic`:
//! `{"version":1,"kind":"local"|"read-only","pubkey":"<hex>","protectedSecret":"<hex of protector blob>"|null}`
#![allow(unused_variables, dead_code)] // remove when implemented

use crate::{IdentitySummary, LoadedIdentity, Result};
use std::path::PathBuf;
use std::sync::Arc;
use zeroize::Zeroizing;

/// Encrypts/decrypts the 32-byte secret key at rest.
pub trait SecretProtector: Send + Sync {
    fn protect(&self, plain: &[u8]) -> Result<Vec<u8>>;
    fn unprotect(&self, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>>;
}

/// Windows DPAPI, current-user scope, `CRYPTPROTECT_UI_FORBIDDEN`, with the
/// fixed optional entropy `b"nosblox-identity-v1"`.
#[cfg(windows)]
pub struct DpapiProtector;

#[cfg(windows)]
impl SecretProtector for DpapiProtector {
    fn protect(&self, plain: &[u8]) -> Result<Vec<u8>> {
        todo!("T1")
    }
    fn unprotect(&self, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        todo!("T1")
    }
}

pub struct IdentityStore {
    dir: PathBuf,
    protector: Arc<dyn SecretProtector>,
}

impl IdentityStore {
    /// `dir` must be absolute (else `IO` error at first use).
    pub fn new(dir: PathBuf, protector: Arc<dyn SecretProtector>) -> Self {
        Self { dir, protector }
    }

    #[cfg(windows)]
    pub fn windows(dir: PathBuf) -> Self {
        Self::new(dir, Arc::new(DpapiProtector))
    }

    /// `Ok(None)` when no identity.json exists.
    pub fn load(&self) -> Result<Option<LoadedIdentity>> {
        todo!("T1")
    }

    /// Generates a new key. `IDENTITY_EXISTS` if one is stored.
    pub fn create(&self) -> Result<IdentitySummary> {
        todo!("T1")
    }

    /// `nsec1…` or 64-hex secret (whitespace trimmed). `IDENTITY_EXISTS` / `INVALID_KEY`.
    pub fn import_secret(&self, input: &str) -> Result<IdentitySummary> {
        todo!("T1")
    }

    /// NIP-49 `ncryptsec1…` plus its password. `INVALID_KEY` / `INVALID_PASSWORD` / `IDENTITY_EXISTS`.
    pub fn import_encrypted(&self, ncryptsec: &str, password: &str) -> Result<IdentitySummary> {
        todo!("T1")
    }

    /// Watch-only identity from `npub1…` / `nprofile1…` / hex (see `parse_public_key`).
    pub fn import_public(&self, input: &str) -> Result<IdentitySummary> {
        todo!("T1")
    }

    /// NIP-49 backup of the local secret (log_n 16, KeySecurity::Medium).
    /// `IDENTITY_MISSING` / `IDENTITY_READ_ONLY` / `INVALID_PASSWORD` (< MIN_BACKUP_PASSWORD_CHARS chars).
    pub fn export_backup(&self, password: &str) -> Result<String> {
        todo!("T1")
    }

    /// Deletes identity.json and social-snapshot.json. Absent is success.
    pub fn remove(&self) -> Result<()> {
        todo!("T1")
    }
}
