//! `blocklist add`, `blocklist remove` and `blocklist list`: the local list of
//! revoked hashes in `<data>/blocklist.json` (verification-and-tips.md 2.6).
//!
//! A listed hash stops install and launch through the existing gate. Adding a
//! hash never deletes anything, and uninstall and restore stay usable.
use super::*;
use nosblox_core::trust::{BlocklistChange, Revocation, TrustStore};

pub(crate) const ADD_QUESTION: &str = "Add this hash to your own blocklist? Install and launch of it will be refused; uninstall and restore stay available.";
pub(crate) const REMOVE_QUESTION: &str = "Remove this hash from your own blocklist? Install and launch of it stop being refused by this list.";
pub(crate) const ADDED: &str = "Added to your own blocklist.";
pub(crate) const ALREADY_LISTED: &str =
    "Already on your own blocklist; nothing was changed and the stored reason is kept.";
pub(crate) const REMOVED: &str = "Removed from your own blocklist.";
pub(crate) const NOT_LISTED: &str = "Not on your own blocklist; nothing was changed.";
pub(crate) const EMPTY: &str = "Your own blocklist is empty.";
pub(crate) const BAD_REASON: &str =
    "Give a reason that is not blank, at most 4,096 bytes and free of control characters";
pub(crate) const BAD_HASH: &str = "Expected a lowercase SHA-256 (64 hex characters)";

/// Every fixed text of the blocklist commands, for the wording check (VA17).
#[cfg(test)]
pub(crate) fn fixed_texts() -> Vec<&'static str> {
    vec![
        ADD_QUESTION,
        REMOVE_QUESTION,
        ADDED,
        ALREADY_LISTED,
        REMOVED,
        NOT_LISTED,
        EMPTY,
        BAD_REASON,
        BAD_HASH,
    ]
}

fn checked_hash(sha256: &str) -> Result<()> {
    if !util::valid_hash(sha256) {
        return Err(Error::new("INVALID_HASH", BAD_HASH));
    }
    Ok(())
}

/// `blocklist add <sha256> --reason <text> [--yes]`. The entry is checked and
/// shown before the question. The read-modify-write runs under the
/// data-directory operation lock (`BUSY` when another command holds it).
pub(crate) fn add(engine: &Engine, sha256: &str, reason: &str, yes: bool) -> Result<()> {
    checked_hash(sha256)?;
    let entry = Revocation {
        sha256: sha256.to_owned(),
        reason: reason.to_owned(),
    };
    if !entry.is_valid() {
        return Err(Error::new("INVALID_BLOCKLIST", BAD_REASON));
    }
    println!("{}  {}", entry.sha256, entry.reason);
    confirm_output(yes, ADD_QUESTION, true)?;
    let _lock = engine.lock()?;
    let change = TrustStore::new(&engine.data_dir)?.blocklist_add(sha256, reason)?;
    println!(
        "{}",
        match change {
            BlocklistChange::AlreadyListed => ALREADY_LISTED,
            _ => ADDED,
        }
    );
    Ok(())
}

/// `blocklist remove <sha256> [--yes]`: the same confirmation and lock as `add`.
pub(crate) fn remove(engine: &Engine, sha256: &str, yes: bool) -> Result<()> {
    checked_hash(sha256)?;
    println!("{sha256}");
    confirm_output(yes, REMOVE_QUESTION, true)?;
    let _lock = engine.lock()?;
    let change = TrustStore::new(&engine.data_dir)?.blocklist_remove(sha256)?;
    println!(
        "{}",
        match change {
            BlocklistChange::NotListed => NOT_LISTED,
            _ => REMOVED,
        }
    );
    Ok(())
}

/// `blocklist list [--json]`: takes no lock and writes nothing. The JSON is the
/// file's own shape, with an empty list when the file is absent.
pub(crate) fn list(engine: &Engine, json: bool) -> Result<()> {
    let entries = TrustStore::new(&engine.data_dir)?.blocklist_entries()?;
    if json {
        return print_json(json!({"schema_version": 1, "revoked": entries}));
    }
    if entries.is_empty() {
        println!("{EMPTY}");
    }
    for entry in entries {
        println!("{}  {}", entry.sha256, entry.reason);
    }
    Ok(())
}
