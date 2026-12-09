//! Identity storage with OS-protected local and signer client keys.
//!
//! File: `<data_dir>/identity.json`, written with `util::write_atomic`:
//! Remote identities additionally store the signer public key and relay URLs.
use crate::{
    ErrorCode, IdentityKind, IdentitySummary, LoadedIdentity, MAX_SIGNER_RELAYS, RemoteIdentity,
    Result, SocialError,
};
use nostr::key::{Keys, PublicKey, SecretKey};
use nostr::nips::nip19::{FromBech32, ToBech32};
use nostr::nips::nip49::{EncryptedSecretKey, KeySecurity};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use zeroize::Zeroizing;

#[cfg(windows)]
use windows_sys::Win32::Foundation::{ERROR_INVALID_PARAMETER, GetLastError, LocalFree};
#[cfg(windows)]
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
#[cfg(windows)]
use zeroize::Zeroize;

#[cfg(target_os = "macos")]
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
};
#[cfg(target_os = "macos")]
use core_foundation::data::CFData;
#[cfg(target_os = "macos")]
use security_framework::{
    item::{ItemAddOptions, ItemAddValue, ItemClass, Location},
    passwords::get_generic_password,
    random::SecRandom,
};

#[cfg(target_os = "linux")]
mod linux;

const IDENTITY_FILE: &str = "identity.json";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredIdentity {
    version: u32,
    kind: IdentityKind,
    pubkey: String,
    #[serde(deserialize_with = "Option::<String>::deserialize")]
    protected_secret: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    remote: Option<StoredRemote>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredRemote {
    signer: String,
    relays: Vec<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_secret"
    )]
    protected_connect_secret: Option<String>,
}

fn present_secret<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<String>, D::Error> {
    String::deserialize(deserializer).map(Some)
}

fn corrupt() -> SocialError {
    SocialError::new(
        ErrorCode::IdentityCorrupt,
        "The stored identity could not be read. Remove it before importing a backup.",
    )
}

/// A keychain that is locked or was refused is worth retrying, so it never reads as
/// corrupt (whose only remedy is Remove); any other unlock failure means the stored
/// blob does not open here.
fn unlock_error(error: SocialError) -> SocialError {
    if error.code == ErrorCode::KeychainUnavailable {
        error
    } else {
        corrupt()
    }
}

fn invalid_key() -> SocialError {
    SocialError::new(
        ErrorCode::InvalidKey,
        "That is not a valid Nostr secret key.",
    )
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 15) as usize] as char);
    }
    out
}

fn decode_hex(input: &str) -> Option<Vec<u8>> {
    fn digit(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            _ => None,
        }
    }
    if !input.len().is_multiple_of(2) {
        return None;
    }
    input
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| Some((digit(pair[0])? << 4) | digit(pair[1])?))
        .collect()
}

#[cfg(windows)]
fn protection_error(code: u32) -> SocialError {
    SocialError::new(
        ErrorCode::ProtectFailed,
        format!("Windows could not protect or unlock the key (Win32 error {code})."),
    )
}

#[cfg(windows)]
fn input_blob(bytes: &[u8]) -> Result<CRYPT_INTEGER_BLOB> {
    Ok(CRYPT_INTEGER_BLOB {
        cbData: bytes
            .len()
            .try_into()
            .map_err(|_| protection_error(ERROR_INVALID_PARAMETER))?,
        pbData: bytes.as_ptr().cast_mut(),
    })
}

#[cfg(windows)]
struct DpapiOutput {
    blob: CRYPT_INTEGER_BLOB,
    plaintext: bool,
}

#[cfg(windows)]
impl DpapiOutput {
    fn new(plaintext: bool) -> Self {
        Self {
            blob: CRYPT_INTEGER_BLOB {
                cbData: 0,
                pbData: std::ptr::null_mut(),
            },
            plaintext,
        }
    }

    fn bytes(&self) -> &[u8] {
        if self.blob.cbData == 0 {
            return &[];
        }
        // SAFETY: Called only after DPAPI succeeds; its allocation contains cbData bytes
        // and remains owned by this guard until Drop.
        unsafe { std::slice::from_raw_parts(self.blob.pbData, self.blob.cbData as usize) }
    }
}

#[cfg(windows)]
impl Drop for DpapiOutput {
    fn drop(&mut self) {
        if !self.blob.pbData.is_null() {
            if self.plaintext && self.blob.cbData != 0 {
                // SAFETY: DPAPI owns a writable allocation of cbData bytes; this guard
                // has exclusive access and erases it before releasing it.
                unsafe {
                    std::slice::from_raw_parts_mut(self.blob.pbData, self.blob.cbData as usize)
                }
                .zeroize();
            }
            // SAFETY: DPAPI output is allocated with LocalAlloc and freed exactly once.
            unsafe { LocalFree(self.blob.pbData.cast()) };
        }
    }
}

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
        let input = input_blob(plain)?;
        let entropy = input_blob(b"nosblox-identity-v1")?;
        let mut output = DpapiOutput::new(false);
        // SAFETY: Input/entropy slices and the output blob live through the call.
        // Optional description, reserved and prompt pointers are null; no UI is allowed.
        let success = unsafe {
            CryptProtectData(
                &input,
                std::ptr::null(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output.blob,
            )
        };
        if success == 0 {
            // SAFETY: GetLastError reads this thread's error immediately after the failure.
            return Err(protection_error(unsafe { GetLastError() }));
        }
        Ok(output.bytes().to_vec())
    }
    fn unprotect(&self, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        let input = input_blob(blob)?;
        let entropy = input_blob(b"nosblox-identity-v1")?;
        let mut output = DpapiOutput::new(true);
        // SAFETY: Input/entropy slices and the output blob live through the call.
        // Optional description, reserved and prompt pointers are null; no UI is allowed.
        let success = unsafe {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output.blob,
            )
        };
        if success == 0 {
            // SAFETY: GetLastError reads this thread's error immediately after the failure.
            return Err(protection_error(unsafe { GetLastError() }));
        }
        Ok(Zeroizing::new(output.bytes().to_vec()))
    }
}

/// `errSecDuplicateItem` and `errSecItemNotFound` (Security framework `SecBase.h`).
#[cfg(target_os = "macos")]
const ERR_SEC_DUPLICATE_ITEM: i32 = -25299;
#[cfg(target_os = "macos")]
const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
#[cfg(target_os = "macos")]
const WRAP_KEY_LEN: usize = 32;
#[cfg(target_os = "macos")]
const NONCE_LEN: usize = 24;

#[cfg(target_os = "macos")]
fn keychain_error(status: i32) -> SocialError {
    SocialError::new(
        ErrorCode::KeychainUnavailable,
        format!("macOS did not let nosblox use its keychain item (keychain status {status})."),
    )
}

/// A blob that does not open with this Mac's wrapping key (tampered, or sealed under
/// another item).
#[cfg(target_os = "macos")]
fn unsealable() -> SocialError {
    SocialError::new(
        ErrorCode::ProtectFailed,
        "The key does not open with this Mac's nosblox keychain item.",
    )
}

#[cfg(target_os = "macos")]
fn random(buffer: &mut [u8]) -> Result<()> {
    SecRandom::default().copy_bytes(buffer).map_err(|_| {
        SocialError::new(
            ErrorCode::ProtectFailed,
            "macOS could not generate random bytes.",
        )
    })
}

/// Where the wrapping key lives. Only ever read or added, never replaced.
#[cfg(target_os = "macos")]
trait WrapKeyItem: Send + Sync {
    fn get(&self) -> Result<Option<Zeroizing<Vec<u8>>>>;
    /// `Ok(false)` when the item already exists; it is left as it is.
    fn add(&self, key: &[u8]) -> Result<bool>;
}

/// A generic password in the default file keychain (the login keychain).
#[cfg(target_os = "macos")]
struct LoginKeychainItem {
    service: String,
    account: String,
}

#[cfg(target_os = "macos")]
impl WrapKeyItem for LoginKeychainItem {
    fn get(&self) -> Result<Option<Zeroizing<Vec<u8>>>> {
        match get_generic_password(&self.service, &self.account) {
            Ok(key) => Ok(Some(Zeroizing::new(key))),
            Err(error) if error.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(None),
            Err(error) => Err(keychain_error(error.code())),
        }
    }

    fn add(&self, key: &[u8]) -> Result<bool> {
        let mut options = ItemAddOptions::new(ItemAddValue::Data {
            class: ItemClass::generic_password(),
            data: CFData::from_buffer(key),
        });
        options
            .set_location(Location::DefaultFileKeychain)
            .set_service(&self.service)
            .set_account_name(&self.account)
            .set_label("nosblox identity key");
        match options.add() {
            Ok(()) => Ok(true),
            Err(error) if error.code() == ERR_SEC_DUPLICATE_ITEM => Ok(false),
            Err(error) => Err(keychain_error(error.code())),
        }
    }
}

/// macOS: XChaCha20-Poly1305 with the associated data `b"nosblox-identity-v1"`,
/// under a random 256-bit wrapping key kept as a generic password in the login
/// keychain (service `nosblox`, account `identity-wrap-v1`). The blob is the 24-byte
/// nonce followed by the ciphertext and tag. Without the keychain item no copy of
/// `identity.json` unlocks the key, as with DPAPI on Windows.
#[cfg(target_os = "macos")]
pub struct KeychainProtector {
    item: Box<dyn WrapKeyItem>,
}

#[cfg(target_os = "macos")]
impl KeychainProtector {
    pub fn new() -> Self {
        Self::login_item("nosblox", "identity-wrap-v1")
    }

    /// Another login-keychain item; the keychain test uses its own and removes it.
    pub fn login_item(service: &str, account: &str) -> Self {
        Self {
            item: Box::new(LoginKeychainItem {
                service: service.to_owned(),
                account: account.to_owned(),
            }),
        }
    }

    fn stored_key(&self) -> Result<Option<Zeroizing<Vec<u8>>>> {
        match self.item.get()? {
            Some(key) if key.len() != WRAP_KEY_LEN => Err(SocialError::new(
                ErrorCode::ProtectFailed,
                "The nosblox keychain item is not a wrapping key.",
            )),
            key => Ok(key),
        }
    }

    /// The wrapping key, created on first use. The item is only ever added, so a key
    /// that protects a stored identity is never overwritten; a process that loses
    /// the race to create it uses the winner's.
    fn key(&self) -> Result<Zeroizing<Vec<u8>>> {
        if let Some(key) = self.stored_key()? {
            return Ok(key);
        }
        let mut key = Zeroizing::new(vec![0u8; WRAP_KEY_LEN]);
        random(&mut key)?;
        if self.item.add(&key)? {
            return Ok(key);
        }
        self.stored_key()?
            .ok_or_else(|| keychain_error(ERR_SEC_ITEM_NOT_FOUND))
    }

    fn cipher(key: &[u8]) -> Result<XChaCha20Poly1305> {
        XChaCha20Poly1305::new_from_slice(key).map_err(|_| unsealable())
    }
}

#[cfg(target_os = "macos")]
impl Default for KeychainProtector {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(target_os = "macos")]
impl SecretProtector for KeychainProtector {
    fn protect(&self, plain: &[u8]) -> Result<Vec<u8>> {
        let cipher = Self::cipher(&self.key()?)?;
        let mut blob = vec![0u8; NONCE_LEN];
        random(&mut blob)?;
        let sealed = cipher
            .encrypt(
                XNonce::from_slice(&blob),
                Payload {
                    msg: plain,
                    aad: b"nosblox-identity-v1",
                },
            )
            .map_err(|_| {
                SocialError::new(ErrorCode::ProtectFailed, "macOS could not protect the key.")
            })?;
        blob.extend_from_slice(&sealed);
        Ok(blob)
    }

    /// Never creates the item: without it, nothing opens.
    fn unprotect(&self, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        let Some((nonce, sealed)) = blob.split_at_checked(NONCE_LEN) else {
            return Err(unsealable());
        };
        // No item: nothing this key was sealed under is left, so retrying cannot help.
        let key = self.stored_key()?.ok_or_else(unsealable)?;
        let plain = Self::cipher(&key)?
            .decrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: sealed,
                    aad: b"nosblox-identity-v1",
                },
            )
            .map_err(|_| unsealable())?;
        Ok(Zeroizing::new(plain))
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

    #[cfg(target_os = "macos")]
    pub fn macos(dir: PathBuf) -> Self {
        Self::new(dir, Arc::new(KeychainProtector::new()))
    }

    #[cfg(target_os = "linux")]
    pub fn linux(dir: PathBuf) -> Self {
        Self::new(dir, Arc::new(linux::LinuxProtector))
    }

    /// `Ok(None)` when no identity.json exists.
    pub fn load(&self) -> Result<Option<LoadedIdentity>> {
        let result = self.load_inner();
        let fields = match &result {
            Ok(Some(identity)) => serde_json::json!({
                "key": nosblox_diag::key(&identity.public_key().to_hex()),
                "kind": match identity {
                    LoadedIdentity::Local(_) => "local",
                    LoadedIdentity::ReadOnly(_) => "read-only",
                    LoadedIdentity::Remote(_) => "remote-signer",
                },
                "ok": true,
            }),
            Ok(None) => serde_json::json!({"ok": false, "code": "NO_IDENTITY"}),
            Err(error) => serde_json::json!({"ok": false, "code": error.code}),
        };
        crate::diag::rec(
            if result.is_err() {
                nosblox_diag::Level::Warn
            } else {
                nosblox_diag::Level::Info
            },
            "identity.loaded",
            None,
            fields,
        );
        result
    }

    fn load_inner(&self) -> Result<Option<LoadedIdentity>> {
        let path = self.identity_path()?;
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(corrupt()),
        };
        let stored: StoredIdentity = serde_json::from_slice(&bytes).map_err(|_| corrupt())?;
        if stored.version != 1 || stored.pubkey.len() != 64 || decode_hex(&stored.pubkey).is_none()
        {
            return Err(corrupt());
        }
        let pk = PublicKey::from_hex(&stored.pubkey).map_err(|_| corrupt())?;
        let identity = match (stored.kind, stored.protected_secret, stored.remote) {
            (IdentityKind::ReadOnly, None, None) => LoadedIdentity::ReadOnly(pk),
            (IdentityKind::Local, Some(blob), None) => {
                let keys = self.unlock_keys(&blob)?;
                if keys.public_key() != pk {
                    return Err(corrupt());
                }
                LoadedIdentity::Local(keys)
            }
            (IdentityKind::Remote, Some(blob), Some(remote)) => {
                if remote.signer.len() != 64
                    || decode_hex(&remote.signer).is_none()
                    || remote.relays.is_empty()
                    || remote.relays.len() > MAX_SIGNER_RELAYS
                {
                    return Err(corrupt());
                }
                LoadedIdentity::Remote(RemoteIdentity {
                    user: pk,
                    signer: PublicKey::from_hex(&remote.signer).map_err(|_| corrupt())?,
                    relays: remote.relays,
                    client_keys: self.unlock_keys(&blob)?,
                    connect_secret: remote
                        .protected_connect_secret
                        .map(|blob| -> Result<String> {
                            let blob = decode_hex(&blob).ok_or_else(corrupt)?;
                            let plain = self.protector.unprotect(&blob).map_err(unlock_error)?;
                            let secret = std::str::from_utf8(&plain).map_err(|_| corrupt())?;
                            Ok(secret.to_owned())
                        })
                        .transpose()?,
                })
            }
            _ => return Err(corrupt()),
        };
        Ok(Some(identity))
    }

    /// Generates a new key. `IDENTITY_EXISTS` if one is stored.
    pub fn create(&self) -> Result<IdentitySummary> {
        self.ensure_missing()?;
        self.store(LoadedIdentity::Local(Keys::generate()))
    }

    /// `nsec1…` or 64-hex secret (whitespace trimmed). `IDENTITY_EXISTS` / `INVALID_KEY`.
    pub fn import_secret(&self, input: &str) -> Result<IdentitySummary> {
        self.ensure_missing()?;
        let input = input.trim();
        let secret = if input.starts_with("nsec1") {
            SecretKey::from_bech32(input)
        } else if input.len() == 64 && input.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            SecretKey::from_hex(input)
        } else {
            return Err(invalid_key());
        }
        .map_err(|_| invalid_key())?;
        self.store(LoadedIdentity::Local(Keys::new(secret)))
    }

    /// NIP-49 `ncryptsec1…` plus its password. `INVALID_KEY` / `INVALID_PASSWORD` / `IDENTITY_EXISTS`.
    pub fn import_encrypted(&self, ncryptsec: &str, password: &str) -> Result<IdentitySummary> {
        self.ensure_missing()?;
        let encrypted =
            EncryptedSecretKey::from_bech32(ncryptsec.trim()).map_err(|_| invalid_key())?;
        let secret = encrypted.decrypt(password).map_err(|_| {
            SocialError::new(
                ErrorCode::InvalidPassword,
                "The backup could not be unlocked.",
            )
        })?;
        self.store(LoadedIdentity::Local(Keys::new(secret)))
    }

    /// Watch-only identity from `npub1…` / `nprofile1…` / hex (see `parse_public_key`).
    pub fn import_public(&self, input: &str) -> Result<IdentitySummary> {
        self.ensure_missing()?;
        self.store(LoadedIdentity::ReadOnly(crate::parse_public_key(input)?))
    }

    /// NIP-49 backup of the local secret (log_n 16, KeySecurity::Medium).
    /// `IDENTITY_MISSING` / `IDENTITY_READ_ONLY` / `INVALID_PASSWORD` (< MIN_BACKUP_PASSWORD_CHARS chars).
    pub fn export_backup(&self, password: &str) -> Result<String> {
        let identity = self.load()?.ok_or_else(|| {
            SocialError::new(
                ErrorCode::IdentityMissing,
                "Create or import an identity first.",
            )
        })?;
        if matches!(identity, LoadedIdentity::Remote(_)) {
            return Err(SocialError::new(
                ErrorCode::IdentityRemote,
                "Your key lives in your signer app.",
            ));
        }
        let keys = identity.keys().ok_or_else(|| {
            SocialError::new(
                ErrorCode::IdentityReadOnly,
                "A read-only identity has no secret key to back up.",
            )
        })?;
        if password.chars().count() < crate::MIN_BACKUP_PASSWORD_CHARS {
            return Err(SocialError::new(
                ErrorCode::InvalidPassword,
                "The backup password must contain at least 8 characters.",
            ));
        }
        EncryptedSecretKey::new(keys.secret_key(), password, 16, KeySecurity::Medium)
            .and_then(|encrypted| encrypted.to_bech32())
            .map_err(|_| SocialError::new(ErrorCode::Internal, "The backup could not be created."))
    }

    /// Persists a connected remote signer: kind `"remote"`, `"remote": {"signer": "<hex>", "relays": [..]}`,
    /// `protectedSecret` = the protected `client_keys` secret. `IDENTITY_EXISTS` if one is stored.
    /// (Task S1; `load` must return `LoadedIdentity::Remote` for such files.)
    pub fn store_remote(&self, remote: &crate::RemoteIdentity) -> Result<IdentitySummary> {
        self.ensure_missing()?;
        self.store(LoadedIdentity::Remote(remote.clone()))
    }

    /// Deletes identity.json and social-snapshot.json. Absent is success.
    pub fn remove(&self) -> Result<()> {
        let path = self.identity_path()?;
        crate::util::remove_if_exists(&path)?;
        crate::util::remove_if_exists(&self.dir.join(crate::snapshot::SNAPSHOT_FILE))
    }

    fn identity_path(&self) -> Result<PathBuf> {
        if !self.dir.is_absolute() {
            return Err(SocialError::new(
                ErrorCode::Io,
                "data directory must be absolute",
            ));
        }
        Ok(self.dir.join(IDENTITY_FILE))
    }

    fn ensure_missing(&self) -> Result<()> {
        if self.identity_path()?.try_exists()? {
            return Err(SocialError::new(
                ErrorCode::IdentityExists,
                "An identity is already stored. Remove it before importing another.",
            ));
        }
        Ok(())
    }

    fn store(&self, identity: LoadedIdentity) -> Result<IdentitySummary> {
        let path = self.identity_path()?;
        let summary = identity.summary();
        let (keys, remote) = match &identity {
            LoadedIdentity::Local(keys) => (Some(keys), None),
            LoadedIdentity::ReadOnly(_) => (None, None),
            LoadedIdentity::Remote(remote) => (
                Some(&remote.client_keys),
                Some(StoredRemote {
                    signer: remote.signer.to_hex(),
                    relays: remote.relays.clone(),
                    protected_connect_secret: remote
                        .connect_secret
                        .as_ref()
                        .map(|secret| {
                            self.protector
                                .protect(secret.as_bytes())
                                .map(|blob| encode_hex(&blob))
                        })
                        .transpose()?,
                }),
            ),
        };
        let protected_secret = match keys {
            Some(keys) => {
                let plain = Zeroizing::new(keys.secret_key().to_secret_bytes());
                Some(encode_hex(&self.protector.protect(plain.as_ref())?))
            }
            None => None,
        };
        let stored = StoredIdentity {
            version: 1,
            kind: summary.kind,
            pubkey: summary.pubkey.clone(),
            protected_secret,
            remote,
        };
        let bytes = serde_json::to_vec(&stored).map_err(|_| {
            SocialError::new(ErrorCode::Internal, "The identity could not be saved.")
        })?;
        crate::util::write_atomic(&path, &bytes)?;
        Ok(summary)
    }

    fn unlock_keys(&self, blob: &str) -> Result<Keys> {
        let blob = decode_hex(blob).ok_or_else(corrupt)?;
        let plain = self.protector.unprotect(&blob).map_err(unlock_error)?;
        if plain.len() != 32 {
            return Err(corrupt());
        }
        let secret = SecretKey::from_slice(&plain).map_err(|_| corrupt())?;
        Ok(Keys::new(secret))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nostr::event::{EventBuilder, FinalizeEvent, Kind};
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    struct XorProtector;

    impl SecretProtector for XorProtector {
        fn protect(&self, plain: &[u8]) -> Result<Vec<u8>> {
            let mut blob = b"xor".to_vec();
            blob.extend(plain.iter().map(|byte| byte ^ 0xa5));
            Ok(blob)
        }

        fn unprotect(&self, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
            let plain = blob.strip_prefix(b"xor").ok_or_else(|| {
                SocialError::new(
                    ErrorCode::ProtectFailed,
                    "The test blob could not be unlocked.",
                )
            })?;
            Ok(Zeroizing::new(
                plain.iter().map(|byte| byte ^ 0xa5).collect(),
            ))
        }
    }

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "nosblox-social-identity-{}-{stamp}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(fs::canonicalize(path).unwrap())
        }

        fn store(&self) -> IdentityStore {
            IdentityStore::new(self.0.clone(), Arc::new(XorProtector))
        }

        fn identity_path(&self) -> PathBuf {
            self.0.join(IDENTITY_FILE)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            // Verify the resolved target is the unique directory this test owns.
            let resolved = fs::canonicalize(&self.0).unwrap();
            assert_eq!(resolved, self.0);
            assert_eq!(
                resolved.parent(),
                Some(fs::canonicalize(std::env::temp_dir()).unwrap().as_path())
            );
            assert!(
                resolved
                    .file_name()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .starts_with("nosblox-social-identity-")
            );
            fs::remove_dir_all(resolved).unwrap();
        }
    }

    fn assert_can_sign(identity: &LoadedIdentity) {
        let event = EventBuilder::new(Kind::TextNote, "identity storage test")
            .finalize(identity.keys().unwrap())
            .unwrap();
        event.verify().unwrap();
        assert_eq!(event.pubkey, identity.public_key());
    }

    fn assert_no_secret(path: &Path, keys: &Keys) {
        let bytes = fs::read(path).unwrap();
        let hex = Zeroizing::new(keys.secret_key().to_secret_hex());
        let nsec = Zeroizing::new(keys.secret_key().to_bech32().unwrap());
        assert!(
            !bytes
                .windows(hex.len())
                .any(|window| window == hex.as_bytes())
        );
        assert!(
            !bytes
                .windows(nsec.len())
                .any(|window| window == nsec.as_bytes())
        );
    }

    #[test]
    fn create_load_and_sign() {
        let dir = TestDir::new();
        let store = dir.store();
        assert!(store.load().unwrap().is_none());
        let summary = store.create().unwrap();
        let identity = store.load().unwrap().unwrap();
        assert_eq!(identity.summary(), summary);
        assert_eq!(summary.kind, IdentityKind::Local);
        assert_can_sign(&identity);
        assert_no_secret(&dir.identity_path(), identity.keys().unwrap());
        let stored: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.identity_path()).unwrap()).unwrap();
        assert_eq!(stored.as_object().unwrap().len(), 4);
        assert_eq!(stored["version"], 1);
        assert_eq!(stored["kind"], "local");
        assert!(decode_hex(stored["protectedSecret"].as_str().unwrap()).is_some());
    }

    #[test]
    fn existing_identity_precedes_key_parsing() {
        let dir = TestDir::new();
        let store = dir.store();
        let summary = store.create().unwrap();
        let before = fs::read(dir.identity_path()).unwrap();
        for result in [
            store.create(),
            store.import_secret("garbage"),
            store.import_encrypted("garbage", "unused"),
            store.import_public("garbage"),
        ] {
            assert_eq!(result.unwrap_err().code, ErrorCode::IdentityExists);
        }
        assert_eq!(fs::read(dir.identity_path()).unwrap(), before);
        assert_eq!(store.load().unwrap().unwrap().summary(), summary);
    }

    #[test]
    fn imports_nsec_and_hex_with_whitespace() {
        let keys = Keys::generate();
        let nsec = Zeroizing::new(keys.secret_key().to_bech32().unwrap());
        let hex = Zeroizing::new(keys.secret_key().to_secret_hex());
        for input in [nsec.as_str(), hex.as_str()] {
            let dir = TestDir::new();
            let store = dir.store();
            let trimmed_input = Zeroizing::new(format!(" \n{input}\t "));
            let summary = store.import_secret(&trimmed_input).unwrap();
            assert_eq!(summary.pubkey, keys.public_key().to_hex());
            let identity = store.load().unwrap().unwrap();
            assert_eq!(identity.public_key(), keys.public_key());
            assert_can_sign(&identity);
            assert_no_secret(&dir.identity_path(), &keys);
        }
    }

    #[test]
    fn invalid_secret_inputs_are_rejected_without_echoing() {
        let dir = TestDir::new();
        let store = dir.store();
        let keys = Keys::generate();
        let nsec = Zeroizing::new(keys.secret_key().to_bech32().unwrap());
        let hex = Zeroizing::new(keys.secret_key().to_secret_hex());
        let bad_nsec = Zeroizing::new(format!("{}broken", nsec.as_str()));
        let bad_hex = Zeroizing::new(format!("{}broken", hex.as_str()));
        for input in [
            "",
            "garbage",
            "nsec1",
            "00",
            bad_nsec.as_str(),
            bad_hex.as_str(),
        ] {
            let error = store.import_secret(input).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidKey);
            assert!(!error.to_string().contains(nsec.as_str()));
            assert!(!error.to_string().contains(hex.as_str()));
            if !input.is_empty() {
                assert!(!error.to_string().contains(input));
            }
        }
        let zero_hex = Zeroizing::new("0".repeat(64));
        assert_eq!(
            store.import_secret(&zero_hex).unwrap_err().code,
            ErrorCode::InvalidKey
        );
        assert!(!dir.identity_path().exists());
    }

    #[test]
    fn imports_npub_as_read_only() {
        let dir = TestDir::new();
        let store = dir.store();
        let pk = Keys::generate().public_key();
        let summary = store.import_public(&crate::npub(&pk)).unwrap();
        assert_eq!(summary.kind, IdentityKind::ReadOnly);
        let identity = store.load().unwrap().unwrap();
        assert!(matches!(identity, LoadedIdentity::ReadOnly(_)));
        assert_eq!(identity.public_key(), pk);
        assert!(identity.keys().is_none());
        let expected = format!(
            "{{\"version\":1,\"kind\":\"read-only\",\"pubkey\":\"{}\",\"protectedSecret\":null}}",
            pk.to_hex()
        );
        assert_eq!(fs::read(dir.identity_path()).unwrap(), expected.as_bytes());
    }

    #[test]
    fn backup_round_trip_and_wrong_password() {
        let original_dir = TestDir::new();
        let original = original_dir.store();
        let summary = original.create().unwrap();
        let password = "backup test password";
        let backup = original.export_backup(password).unwrap();
        let encrypted = EncryptedSecretKey::from_bech32(&backup).unwrap();
        assert_eq!(encrypted.log_n(), 16);
        assert_eq!(encrypted.key_security(), KeySecurity::Medium);

        let restored_dir = TestDir::new();
        let restored = restored_dir.store();
        let error = restored
            .import_encrypted(&backup, "wrong password")
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidPassword);
        assert!(!error.to_string().contains("wrong password"));
        assert!(!error.to_string().contains(password));
        assert!(!restored_dir.identity_path().exists());
        assert_eq!(
            restored
                .import_encrypted(" \ninvalid\t", password)
                .unwrap_err()
                .code,
            ErrorCode::InvalidKey
        );
        assert_eq!(
            restored
                .import_encrypted(&format!(" \n{backup}\t"), password)
                .unwrap(),
            summary
        );
        let identity = restored.load().unwrap().unwrap();
        assert_can_sign(&identity);
        assert_no_secret(&restored_dir.identity_path(), identity.keys().unwrap());
        assert_eq!(identity.summary(), summary);
    }

    #[test]
    fn backup_requires_local_identity_and_eight_characters() {
        let dir = TestDir::new();
        let store = dir.store();
        assert_eq!(
            store.export_backup("long enough").unwrap_err().code,
            ErrorCode::IdentityMissing
        );
        store
            .import_public(&crate::npub(&Keys::generate().public_key()))
            .unwrap();
        assert_eq!(
            store.export_backup("long enough").unwrap_err().code,
            ErrorCode::IdentityReadOnly
        );
        store.remove().unwrap();
        store.create().unwrap();
        for password in ["", "1234567", "ééééééé"] {
            let error = store.export_backup(password).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidPassword);
            if !password.is_empty() {
                assert!(!error.to_string().contains(password));
            }
        }
    }

    #[test]
    fn corrupt_files_are_rejected_and_preserved() {
        let dir = TestDir::new();
        let store = dir.store();
        store.create().unwrap();
        let valid: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.identity_path()).unwrap()).unwrap();
        let mut cases = vec![("malformed JSON", b"{broken".to_vec())];
        for (label, field, value) in [
            ("version", "version", serde_json::json!(2)),
            ("kind", "kind", serde_json::json!("unknown")),
            ("bad pubkey", "pubkey", serde_json::json!("not hex")),
            (
                "uppercase pubkey",
                "pubkey",
                serde_json::json!("A".repeat(64)),
            ),
            (
                "pubkey mismatch",
                "pubkey",
                serde_json::json!(Keys::generate().public_key().to_hex()),
            ),
            (
                "local null blob",
                "protectedSecret",
                serde_json::Value::Null,
            ),
            ("bad blob hex", "protectedSecret", serde_json::json!("gg")),
            ("odd blob hex", "protectedSecret", serde_json::json!("0")),
            (
                "uppercase blob hex",
                "protectedSecret",
                serde_json::json!("FF"),
            ),
            (
                "unprotect failure",
                "protectedSecret",
                serde_json::json!("00"),
            ),
            (
                "short plaintext",
                "protectedSecret",
                serde_json::json!(encode_hex(&XorProtector.protect(&[1; 31]).unwrap())),
            ),
            (
                "long plaintext",
                "protectedSecret",
                serde_json::json!(encode_hex(&XorProtector.protect(&[1; 33]).unwrap())),
            ),
            (
                "invalid scalar",
                "protectedSecret",
                serde_json::json!(encode_hex(&XorProtector.protect(&[0; 32]).unwrap())),
            ),
            (
                "read-only with blob",
                "kind",
                serde_json::json!("read-only"),
            ),
        ] {
            let mut broken = valid.clone();
            broken[field] = value;
            cases.push((label, serde_json::to_vec(&broken).unwrap()));
        }
        let mut missing_blob = valid.clone();
        missing_blob
            .as_object_mut()
            .unwrap()
            .remove("protectedSecret");
        cases.push((
            "missing blob field",
            serde_json::to_vec(&missing_blob).unwrap(),
        ));
        for (label, bytes) in cases {
            fs::write(dir.identity_path(), &bytes).unwrap();
            assert_eq!(
                store.load().unwrap_err().code,
                ErrorCode::IdentityCorrupt,
                "{label}"
            );
            assert_eq!(fs::read(dir.identity_path()).unwrap(), bytes, "{label}");
        }
    }

    #[test]
    fn unreadable_identity_is_corrupt_and_preserved() {
        let dir = TestDir::new();
        fs::create_dir(dir.identity_path()).unwrap();
        assert_eq!(
            dir.store().load().unwrap_err().code,
            ErrorCode::IdentityCorrupt
        );
        assert!(dir.identity_path().is_dir());
    }

    #[test]
    fn removal_deletes_identity_and_snapshot_and_is_idempotent() {
        let dir = TestDir::new();
        let store = dir.store();
        store.create().unwrap();
        let snapshot = dir.0.join(crate::snapshot::SNAPSHOT_FILE);
        fs::write(&snapshot, b"{}").unwrap();
        let unrelated = dir.0.join("keep.txt");
        fs::write(&unrelated, b"keep").unwrap();
        store.remove().unwrap();
        store.remove().unwrap();
        assert!(!dir.identity_path().exists());
        assert!(!snapshot.exists());
        assert!(store.load().unwrap().is_none());
        assert_eq!(fs::read(unrelated).unwrap(), b"keep");
    }

    #[test]
    fn all_disk_methods_reject_relative_directories_first() {
        let store = IdentityStore::new(PathBuf::from("relative"), Arc::new(XorProtector));
        let errors = [
            store.load().unwrap_err(),
            store.create().unwrap_err(),
            store.import_secret("garbage").unwrap_err(),
            store.import_encrypted("garbage", "unused").unwrap_err(),
            store.import_public("garbage").unwrap_err(),
            store.export_backup("short").unwrap_err(),
            store.remove().unwrap_err(),
        ];
        for error in errors {
            assert_eq!(error.code, ErrorCode::Io);
            assert_eq!(error.message, "data directory must be absolute");
        }
    }

    #[test]
    fn existing_identity_errors_do_not_echo_secret_input() {
        let dir = TestDir::new();
        let store = dir.store();
        store.create().unwrap();
        let keys = Keys::generate();
        let nsec = Zeroizing::new(keys.secret_key().to_bech32().unwrap());
        let hex = Zeroizing::new(keys.secret_key().to_secret_hex());
        for input in [nsec.as_str(), hex.as_str()] {
            let error = store.import_secret(input).unwrap_err();
            assert_eq!(error.code, ErrorCode::IdentityExists);
            assert!(!error.to_string().contains(input));
        }
    }

    #[test]
    fn hex_codec_is_lowercase_and_rejects_invalid_encoding() {
        let bytes: Vec<u8> = (0..=255).collect();
        let hex = encode_hex(&bytes);
        assert!(
            hex.bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        );
        assert_eq!(decode_hex(&hex).unwrap(), bytes);
        assert_eq!(decode_hex(""), Some(Vec::new()));
        for bad in ["a", "AA", "gg", "é", " 00"] {
            assert!(decode_hex(bad).is_none());
        }
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_protect_unprotect_round_trip() {
        let keys = Keys::generate();
        let plain = Zeroizing::new(keys.secret_key().to_secret_bytes());
        let blob = DpapiProtector.protect(plain.as_ref()).unwrap();
        let restored = DpapiProtector.unprotect(&blob).unwrap();
        assert!(restored.as_slice() == plain.as_slice());
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_tampered_blob_fails() {
        let plain = Zeroizing::new(Keys::generate().secret_key().to_secret_bytes());
        let mut blob = DpapiProtector.protect(plain.as_ref()).unwrap();
        let last = blob.last_mut().unwrap();
        *last ^= 1;
        let error = match DpapiProtector.unprotect(&blob) {
            Err(error) => error,
            Ok(_) => panic!("DPAPI accepted a tampered blob"),
        };
        assert_eq!(error.code, ErrorCode::ProtectFailed);
        assert!(error.message.contains("Win32 error "));
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_create_load_round_trip() {
        let dir = TestDir::new();
        let store = IdentityStore::windows(dir.0.clone());
        let summary = store.create().unwrap();
        let identity = IdentityStore::windows(dir.0.clone())
            .load()
            .unwrap()
            .unwrap();
        assert_eq!(identity.summary(), summary);
        assert_can_sign(&identity);
        assert_no_secret(&dir.identity_path(), identity.keys().unwrap());
    }

    /// A wrapping-key item in memory, shared with the test that inspects it.
    #[cfg(target_os = "macos")]
    #[derive(Default)]
    struct MemoryItem {
        key: std::sync::Mutex<Option<Vec<u8>>>,
        /// Another process adds its key between this one's `get` and `add`.
        racer: Option<Vec<u8>>,
    }

    #[cfg(target_os = "macos")]
    impl WrapKeyItem for Arc<MemoryItem> {
        fn get(&self) -> Result<Option<Zeroizing<Vec<u8>>>> {
            Ok(self.key.lock().unwrap().clone().map(Zeroizing::new))
        }
        fn add(&self, key: &[u8]) -> Result<bool> {
            let mut stored = self.key.lock().unwrap();
            if let Some(racer) = &self.racer {
                *stored = Some(racer.clone());
            }
            if stored.is_some() {
                return Ok(false);
            }
            *stored = Some(key.to_vec());
            Ok(true)
        }
    }

    #[cfg(target_os = "macos")]
    fn memory(item: &Arc<MemoryItem>) -> KeychainProtector {
        KeychainProtector {
            item: Box::new(item.clone()),
        }
    }

    #[cfg(target_os = "macos")]
    fn stored(item: &MemoryItem) -> Option<Vec<u8>> {
        item.key.lock().unwrap().clone()
    }

    #[cfg(target_os = "macos")]
    fn open_with(key: &[u8], blob: &[u8]) -> Vec<u8> {
        let (nonce, sealed) = blob.split_at(NONCE_LEN);
        XChaCha20Poly1305::new_from_slice(key)
            .unwrap()
            .decrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: sealed,
                    aad: b"nosblox-identity-v1",
                },
            )
            .unwrap()
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn keychain_protect_unprotect_round_trip() {
        let item = Arc::new(MemoryItem::default());
        let plain = Zeroizing::new(Keys::generate().secret_key().to_secret_bytes());
        let blob = memory(&item).protect(plain.as_ref()).unwrap();
        assert_eq!(blob.len(), NONCE_LEN + 32 + 16);
        assert!(!blob.windows(32).any(|window| window == plain.as_slice()));
        let key = stored(&item).unwrap();
        assert_eq!(key.len(), WRAP_KEY_LEN);
        assert!(open_with(&key, &blob) == plain.as_slice());
        assert!(memory(&item).unprotect(&blob).unwrap().as_slice() == plain.as_slice());
        // A fresh nonce each time, under the same item.
        let again = memory(&item).protect(plain.as_ref()).unwrap();
        assert_ne!(again[..NONCE_LEN], blob[..NONCE_LEN]);
        assert_eq!(stored(&item).unwrap(), key);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn keychain_tampered_or_short_blob_fails() {
        let item = Arc::new(MemoryItem::default());
        let plain = Zeroizing::new(Keys::generate().secret_key().to_secret_bytes());
        let blob = memory(&item).protect(plain.as_ref()).unwrap();
        for index in [0, NONCE_LEN, blob.len() - 1] {
            let mut tampered = blob.clone();
            tampered[index] ^= 1;
            let error = match memory(&item).unprotect(&tampered) {
                Err(error) => error,
                Ok(_) => panic!("byte {index} tampered and still opened"),
            };
            assert_eq!(error.code, ErrorCode::ProtectFailed);
        }
        assert!(memory(&item).unprotect(&blob[..NONCE_LEN - 1]).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn another_item_cannot_open_the_key_and_an_unlock_creates_nothing() {
        let mine = Arc::new(MemoryItem::default());
        let other = Arc::new(MemoryItem::default());
        let plain = Zeroizing::new(Keys::generate().secret_key().to_secret_bytes());
        let blob = memory(&mine).protect(plain.as_ref()).unwrap();
        assert!(memory(&other).unprotect(&blob).is_err());
        assert!(stored(&other).is_none());
        memory(&other).protect(b"other").unwrap();
        assert!(memory(&other).unprotect(&blob).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_existing_key_is_used_and_never_replaced() {
        let existing = vec![7u8; WRAP_KEY_LEN];
        let plain = Zeroizing::new(Keys::generate().secret_key().to_secret_bytes());
        // Present before the first protect.
        let item = Arc::new(MemoryItem::default());
        *item.key.lock().unwrap() = Some(existing.clone());
        let blob = memory(&item).protect(plain.as_ref()).unwrap();
        assert_eq!(stored(&item).unwrap(), existing);
        assert!(open_with(&existing, &blob) == plain.as_slice());
        // Added by another process between this one's look and its add.
        let raced = Arc::new(MemoryItem {
            racer: Some(existing.clone()),
            ..MemoryItem::default()
        });
        let blob = memory(&raced).protect(plain.as_ref()).unwrap();
        assert_eq!(stored(&raced).unwrap(), existing);
        assert!(open_with(&existing, &blob) == plain.as_slice());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_item_that_is_not_a_wrapping_key_is_refused() {
        let item = Arc::new(MemoryItem::default());
        *item.key.lock().unwrap() = Some(vec![1; 16]);
        assert!(memory(&item).protect(&[2; 32]).is_err());
        assert_eq!(stored(&item).unwrap(), vec![1; 16]);
    }

    /// A login keychain that refuses every read (status -25293, a denied prompt).
    #[cfg(target_os = "macos")]
    struct DeniedItem;

    #[cfg(target_os = "macos")]
    impl WrapKeyItem for DeniedItem {
        fn get(&self) -> Result<Option<Zeroizing<Vec<u8>>>> {
            Err(keychain_error(-25293))
        }
        fn add(&self, _key: &[u8]) -> Result<bool> {
            Err(keychain_error(-25293))
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_refused_keychain_is_retryable_and_a_missing_item_is_corrupt() {
        let item = Arc::new(MemoryItem::default());
        let dir = TestDir::new();
        let summary = IdentityStore::new(dir.0.clone(), Arc::new(memory(&item)))
            .create()
            .unwrap();
        let saved = fs::read(dir.identity_path()).unwrap();
        let denied = KeychainProtector {
            item: Box::new(DeniedItem),
        };
        let error = match IdentityStore::new(dir.0.clone(), Arc::new(denied)).load() {
            Err(error) => error,
            Ok(_) => panic!("a refused keychain opened the identity"),
        };
        assert_eq!(error.code, ErrorCode::KeychainUnavailable);
        assert_eq!(fs::read(dir.identity_path()).unwrap(), saved);
        let identity = IdentityStore::new(dir.0.clone(), Arc::new(memory(&item)))
            .load()
            .unwrap()
            .unwrap();
        assert_eq!(identity.summary(), summary);
        let empty = Arc::new(MemoryItem::default());
        let error = match IdentityStore::new(dir.0.clone(), Arc::new(memory(&empty))).load() {
            Err(error) => error,
            Ok(_) => panic!("an empty keychain opened the identity"),
        };
        assert_eq!(error.code, ErrorCode::IdentityCorrupt);
        assert!(stored(&empty).is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn keychain_create_load_round_trip() {
        let item = Arc::new(MemoryItem::default());
        let dir = TestDir::new();
        let store = IdentityStore::new(dir.0.clone(), Arc::new(memory(&item)));
        let summary = store.create().unwrap();
        let identity = IdentityStore::new(dir.0.clone(), Arc::new(memory(&item)))
            .load()
            .unwrap()
            .unwrap();
        assert_eq!(identity.summary(), summary);
        assert_can_sign(&identity);
        assert_no_secret(&dir.identity_path(), identity.keys().unwrap());
    }

    /// The real login keychain, with an item of the test's own (service `nosblox-test`)
    /// removed before and after. An SSH session cannot use the login keychain
    /// (status -25308), so this runs only on request, from a Terminal on the Mac:
    /// `cargo test -p nosblox-social --lib login_keychain -- --ignored`.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "needs the login keychain of a desktop session"]
    fn login_keychain_round_trip() {
        use security_framework::passwords::delete_generic_password;
        let account = format!("identity-wrap-test-{}", std::process::id());
        let _ = delete_generic_password("nosblox-test", &account);
        let protector = KeychainProtector::login_item("nosblox-test", &account);
        let plain = Zeroizing::new(Keys::generate().secret_key().to_secret_bytes());
        let result = protector.protect(plain.as_ref()).and_then(|blob| {
            let key = get_generic_password("nosblox-test", &account).unwrap();
            assert!(open_with(&key, &blob) == plain.as_slice());
            KeychainProtector::login_item("nosblox-test", &account).unprotect(&blob)
        });
        let _ = delete_generic_password("nosblox-test", &account);
        assert!(result.unwrap().as_slice() == plain.as_slice());
    }
}
