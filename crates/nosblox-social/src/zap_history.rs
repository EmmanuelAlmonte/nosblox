//! Local zap history: one entry per invoice shown
//! (docs/design/verification-and-tips.md 3.8, row ZT6).
//!
//! `<social data>/zaps.json`, bound to the identity. A closed schema: time,
//! target kind, recipient public key, amount, mode, provider domain, payment
//! hash, state. No invoice string and no secret. Local only; removed with the
//! identity. It records that an invoice was shown, never that anything was
//! paid: nosblox does not pay and cannot know.
//!
//! The store takes `payment_hash` and `state` as caller inputs, so it does
//! not depend on the invoice or receipt code.

use crate::util::{remove_if_exists, write_atomic};
use crate::zap_policy::validate_host;
use crate::zap_receipt::ZapState;
use crate::zap_request::ZapMode;
use crate::zap_split::{MAX_TOTAL_SAT, MIN_TOTAL_SAT};
use crate::{ErrorCode, Result, SocialError};
use nostr::key::PublicKey;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const ZAP_HISTORY_FILE: &str = "zaps.json";
/// A 501st entry drops the oldest.
pub const MAX_ZAP_HISTORY_ENTRIES: usize = 500;
pub const MAX_ZAP_HISTORY_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ZapTargetKind {
    Contact,
    Package,
}

/// One invoice that was shown. Every mode stores the recipient, the provider
/// domain and the payment hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ZapHistoryEntry {
    /// Unix seconds at which the invoice was shown.
    pub time: u64,
    pub target_kind: ZapTargetKind,
    /// 64 lower-case hex characters.
    pub recipient: String,
    pub amount_sat: u64,
    pub mode: ZapMode,
    pub provider_domain: String,
    /// 64 lower-case hex characters.
    pub payment_hash: String,
    pub state: ZapState,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredZaps {
    version: u32,
    /// Owner public key, hex.
    owner: String,
    /// Oldest first.
    entries: Vec<ZapHistoryEntry>,
}

fn lower_hex_64(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid(entry: &ZapHistoryEntry) -> bool {
    lower_hex_64(&entry.recipient)
        // `from_hex` accepts any 32 bytes; `xonly` is the curve check.
        && PublicKey::from_hex(&entry.recipient).is_ok_and(|key| key.xonly().is_ok())
        && lower_hex_64(&entry.payment_hash)
        && (MIN_TOTAL_SAT..=MAX_TOTAL_SAT).contains(&entry.amount_sat)
        && validate_host(&entry.provider_domain).is_ok_and(|host| host == entry.provider_domain)
        && match entry.mode {
            ZapMode::Private => entry.state == ZapState::NoReceiptExpected,
            ZapMode::Public | ZapMode::Anonymous => entry.state != ZapState::NoReceiptExpected,
        }
}

/// Why the history file gave no entries.
enum ReadFailure {
    /// The file exists and could not be opened or read (in use by another
    /// program, no access, a disk error). It may be whole, so it is never
    /// taken for an empty history and never replaced.
    Io,
    /// The file was read and is not this identity's history in this schema.
    Unusable,
}

fn unreadable(failure: ReadFailure) -> SocialError {
    SocialError::new(
        ErrorCode::Io,
        match failure {
            ReadFailure::Io => "Your saved tip history could not be read. Try again.",
            ReadFailure::Unusable => {
                "Your saved tip history could not be read. Tips are not affected."
            }
        },
    )
}

/// `record` failed at the file: fixed words, never the operating system's.
fn not_saved() -> SocialError {
    SocialError::new(
        ErrorCode::ZapHistoryFailed,
        "Your tip history could not be saved, so no invoice is shown. Try again.",
    )
}

/// `set_state` failed at the file: fixed words, never the operating system's.
fn not_updated() -> SocialError {
    SocialError::new(
        ErrorCode::ZapHistoryFailed,
        "Your tip history could not be updated.",
    )
}

pub struct ZapHistoryStore {
    path: PathBuf,
}

impl ZapHistoryStore {
    /// Creates no file and no directory.
    pub fn new(data_dir: &Path) -> Self {
        Self {
            path: data_dir.join(ZAP_HISTORY_FILE),
        }
    }

    /// `Ok(None)` only when no file exists. `ReadFailure::Io` when the file
    /// is there and cannot be opened or read. `ReadFailure::Unusable` when it
    /// was read and is over 1 MiB, is not this schema, holds an invalid entry
    /// or more than 500, or belongs to another identity.
    fn read(
        &self,
        owner: &PublicKey,
    ) -> std::result::Result<Option<Vec<ZapHistoryEntry>>, ReadFailure> {
        let file = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(ReadFailure::Io),
        };
        let mut bytes = Vec::new();
        file.take(MAX_ZAP_HISTORY_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| ReadFailure::Io)?;
        if bytes.len() as u64 > MAX_ZAP_HISTORY_BYTES {
            return Err(ReadFailure::Unusable);
        }
        let stored: StoredZaps =
            serde_json::from_slice(&bytes).map_err(|_| ReadFailure::Unusable)?;
        if stored.version != 1
            || stored.owner != owner.to_hex()
            || stored.entries.len() > MAX_ZAP_HISTORY_ENTRIES
            || !stored.entries.iter().all(valid)
        {
            return Err(ReadFailure::Unusable);
        }
        Ok(Some(stored.entries))
    }

    /// `failed` is the caller's fixed error for a write that did not happen.
    fn write(
        &self,
        owner: &PublicKey,
        mut entries: Vec<ZapHistoryEntry>,
        failed: fn() -> SocialError,
    ) -> Result<()> {
        loop {
            let excess = entries.len().saturating_sub(MAX_ZAP_HISTORY_ENTRIES);
            entries.drain(..excess);
            let stored = StoredZaps {
                version: 1,
                owner: owner.to_hex(),
                entries,
            };
            let bytes = serde_json::to_vec_pretty(&stored).map_err(|_| {
                SocialError::new(ErrorCode::Internal, "Tip history could not be encoded.")
            })?;
            if bytes.len() as u64 <= MAX_ZAP_HISTORY_BYTES {
                // The operating system's error text stays here.
                return write_atomic(&self.path, &bytes).map_err(|_| failed());
            }
            // Cannot happen with valid entries; drop the oldest and retry.
            entries = stored.entries;
            if entries.is_empty() {
                return Err(failed());
            }
            entries.remove(0);
        }
    }

    /// The entries for `owner`, oldest first. History never shows `waiting`:
    /// a `waiting` entry found on load is read as `watch-ended`. A file that
    /// cannot be used is an `IO` error and is left in place.
    pub fn load(&self, owner: &PublicKey) -> Result<Vec<ZapHistoryEntry>> {
        let mut entries = self.read(owner).map_err(unreadable)?.unwrap_or_default();
        for entry in &mut entries {
            if entry.state == ZapState::Waiting {
                entry.state = ZapState::WatchEnded;
            }
        }
        Ok(entries)
    }

    /// Adds one entry: an invoice was shown. A 501st entry drops the oldest.
    /// A history file that was read and cannot be used (corrupt, oversize,
    /// another identity's) is treated as empty and replaced, so a damaged
    /// file never stands in the way of a tip. An invalid `entry` is
    /// `INTERNAL` and nothing is written.
    ///
    /// A file that exists and cannot be read is not an empty history: it is
    /// left as it is, nothing is recorded, and the error is
    /// `ZAP_HISTORY_FAILED`. So is a write that fails. Both are fixed
    /// sentences.
    pub fn record(&self, owner: &PublicKey, entry: ZapHistoryEntry) -> Result<()> {
        if !valid(&entry) {
            return Err(SocialError::new(
                ErrorCode::Internal,
                "The tip could not be added to your history.",
            ));
        }
        let mut entries = match self.read(owner) {
            Ok(entries) => entries.unwrap_or_default(),
            Err(ReadFailure::Unusable) => Vec::new(),
            Err(ReadFailure::Io) => return Err(not_saved()),
        };
        entries.push(entry);
        self.write(owner, entries, not_saved)
    }

    /// Sets the state of the newest zap entry with this payment hash, and
    /// returns whether one was changed. `receipt-seen` is final, a private
    /// tip's `no-receipt-expected` never changes, and no entry becomes
    /// `no-receipt-expected` later. No file, or a file that was read and
    /// cannot be used, has nothing to change. A file that cannot be read, or
    /// a write that fails, is `ZAP_HISTORY_FAILED` and the file is left as
    /// it is.
    pub fn set_state(
        &self,
        owner: &PublicKey,
        payment_hash: &str,
        state: ZapState,
    ) -> Result<bool> {
        if state == ZapState::NoReceiptExpected {
            return Ok(false);
        }
        let mut entries = match self.read(owner) {
            Ok(Some(entries)) => entries,
            Ok(None) | Err(ReadFailure::Unusable) => return Ok(false),
            Err(ReadFailure::Io) => return Err(not_updated()),
        };
        let Some(entry) = entries.iter_mut().rev().find(|entry| {
            entry.payment_hash == payment_hash
                && !matches!(
                    entry.state,
                    ZapState::ReceiptSeen | ZapState::NoReceiptExpected
                )
        }) else {
            return Ok(false);
        };
        if entry.state == state {
            return Ok(false);
        }
        entry.state = state;
        self.write(owner, entries, not_updated)?;
        Ok(true)
    }

    /// Removes the file; absent is success. Called when the identity is
    /// removed.
    pub fn remove(&self) -> Result<()> {
        remove_if_exists(&self.path)
    }
}
