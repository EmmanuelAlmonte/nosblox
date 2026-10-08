//! Persisted social state and pure event interpretation (task T2). No network.
//!
//! File: `<data_dir>/social-snapshot.json`, written with `util::write_atomic`.
#![allow(unused_variables, dead_code)] // remove when implemented

use crate::{ProfileView, RelayEntry, Result, SocialConfig, SocialSnapshot};
use nostr::event::Event;
use nostr::key::PublicKey;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const SNAPSHOT_FILE: &str = "social-snapshot.json";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedProfile {
    pub created_at: u64,
    pub profile: ProfileView,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredSocial {
    /// Always 1.
    pub version: u32,
    /// Owner public key, hex.
    pub owner: String,
    /// Newest valid owner kind-3 seen (fetched or published).
    pub contacts_event: Option<Event>,
    /// Newest valid owner kind-0.
    pub metadata_event: Option<Event>,
    /// Newest valid owner kind-10002.
    pub relay_list_event: Option<Event>,
    /// Relay choice saved locally (read-only identity, or before any relay list exists).
    pub local_relays: Option<Vec<RelayEntry>>,
    /// Newest kind-0 per contact, keyed by hex pubkey. Only for pubkeys in the follow list.
    pub profiles: BTreeMap<String, CachedProfile>,
    pub synced_at: Option<u64>,
}

impl StoredSocial {
    pub fn empty(owner: &PublicKey) -> Self {
        todo!("T2")
    }

    /// Considers one received event. Accepts it only if: the signature verifies;
    /// it is within the size limit for its kind; and it is (a) the owner's kind 0,
    /// 3 or 10002 strictly newer than the stored one (equal `created_at`: keep the
    /// lower event id, per NIP-01), or (b) a kind 0 from a pubkey in the current
    /// follow list, newer than the cached profile. Returns true if state changed.
    pub fn offer(&mut self, event: &Event) -> bool {
        todo!("T2")
    }

    /// The relays in effect: relay list event, else `local_relays`, else
    /// `config.default_relays`.
    pub fn effective_relays(&self, config: &SocialConfig) -> Vec<RelayEntry> {
        todo!("T2")
    }

    /// Public view for the UI. Contacts in follow-list order, each with its cached profile.
    pub fn to_snapshot(&self, config: &SocialConfig) -> SocialSnapshot {
        todo!("T2")
    }
}

/// Follow list from a kind-3: `p` tags in order, invalid pubkeys skipped,
/// duplicates removed (first kept), at most MAX_CONTACTS. Tuple: (pubkey,
/// relay hint if a valid relay URL, petname truncated to MAX_PETNAME_CHARS).
pub fn contacts_from_event(event: &Event) -> Vec<(PublicKey, Option<String>, Option<String>)> {
    todo!("T2")
}

/// Display fields from a kind-0 content JSON object; non-object or invalid JSON
/// gives None. Strings trimmed, control characters removed, truncated to limits;
/// empty becomes None. Reads `display_name`, falling back to `displayName`.
pub fn profile_from_metadata(event: &Event) -> Option<ProfileView> {
    todo!("T2")
}

/// NIP-65 `r` tags: marker "read" / "write" / none (= both). Invalid URLs
/// skipped (production rules: wss only), duplicates merged, at most MAX_RELAYS.
pub fn relays_from_event(event: &Event) -> Vec<RelayEntry> {
    todo!("T2")
}

pub struct SnapshotStore {
    path: PathBuf,
}

impl SnapshotStore {
    pub fn new(data_dir: &std::path::Path) -> Self {
        Self {
            path: data_dir.join(SNAPSHOT_FILE),
        }
    }

    /// Missing file: `StoredSocial::empty`. Malformed file, wrong version, owner
    /// mismatch, or any stored event failing verification: rename the file to
    /// `social-snapshot.json.corrupt-<unix secs>` and return empty.
    pub fn load(&self, owner: &PublicKey) -> Result<StoredSocial> {
        todo!("T2")
    }

    pub fn save(&self, state: &StoredSocial) -> Result<()> {
        todo!("T2")
    }
}
