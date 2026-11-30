//! Shared contract types. These serialize (camelCase) straight to the desktop UI;
//! the TypeScript mirror is in `apps/desktop/src/api/types.ts`. Change both together.

use crate::{ErrorCode, Result, SocialError};
use nostr::key::{Keys, PublicKey};
use nostr::nips::nip19::{FromBech32, Nip19Profile, ToBech32};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Duration;

// ---- Limits ---------------------------------------------------------------

pub const MAX_RELAYS: usize = 16;
pub const MAX_CONTACTS: usize = 5_000;
/// Character (not byte) limits applied to profile fields we display or publish.
pub const MAX_NAME_CHARS: usize = 64;
pub const MAX_ABOUT_CHARS: usize = 500;
pub const MAX_NIP05_CHARS: usize = 128;
pub const MAX_PETNAME_CHARS: usize = 64;
/// Received events larger than this (JSON bytes) are ignored.
pub const MAX_METADATA_EVENT_BYTES: usize = 64 * 1024;
pub const MAX_CONTACTS_EVENT_BYTES: usize = 1024 * 1024;
pub const MAX_RELAY_LIST_EVENT_BYTES: usize = 64 * 1024;
/// Authors per kind-0 fetch filter when loading contact profiles.
pub const PROFILE_FETCH_CHUNK: usize = 250;
/// At most this many followers (kind-3 lists that follow the owner) are kept.
pub const MAX_FOLLOWERS: usize = 1_000;
pub const MIN_BACKUP_PASSWORD_CHARS: usize = 8;
pub const MAX_SIGNER_RELAYS: usize = 4;
/// Bound on every remote-signer request (the player may approve on a phone).
pub const SIGNER_TIMEOUT: Duration = Duration::from_secs(60);

// ---- Identity -------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IdentityKind {
    /// Secret key stored locally, protected by Windows DPAPI. Can sign.
    Local,
    /// Public key only ("watch"). Can read, cannot publish.
    ReadOnly,
    /// NIP-46 remote signer (signer app). Can sign; the key never touches this PC.
    Remote,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentitySummary {
    pub kind: IdentityKind,
    /// 64-char lowercase hex.
    pub pubkey: String,
    pub npub: String,
}

/// A loaded identity. `Keys` stays inside this crate's process memory.
#[derive(Clone)]
pub enum LoadedIdentity {
    Local(Keys),
    ReadOnly(PublicKey),
    Remote(RemoteIdentity),
}

/// A NIP-46 connection. `client_keys` is nosblox's session key for this signer
/// (DPAPI-protected at rest); whoever holds it can ask the signer for signatures.
#[derive(Clone)]
pub struct RemoteIdentity {
    /// The user's public key, as reported by the signer at connect.
    pub user: PublicKey,
    /// The remote signer's public key (from the bunker URI).
    pub signer: PublicKey,
    /// Normalized signer relay URLs (1..=MAX_SIGNER_RELAYS).
    pub relays: Vec<String>,
    pub client_keys: Keys,
    /// The bunker URI's connect secret, if it had one. DPAPI-protected at rest.
    /// Sessions first connect without it (NIP-46 single use) and retry with it
    /// only if the signer refuses (some signers require it on every connect).
    pub connect_secret: Option<String>,
}

impl LoadedIdentity {
    pub fn public_key(&self) -> PublicKey {
        match self {
            Self::Local(keys) => keys.public_key(),
            Self::ReadOnly(pk) => *pk,
            Self::Remote(remote) => remote.user,
        }
    }
    /// Local secret keys only. Remote identities sign through `signer::EventSigner`.
    pub fn keys(&self) -> Option<&Keys> {
        match self {
            Self::Local(keys) => Some(keys),
            Self::ReadOnly(_) | Self::Remote(_) => None,
        }
    }
    pub fn can_sign(&self) -> bool {
        !matches!(self, Self::ReadOnly(_))
    }
    pub fn summary(&self) -> IdentitySummary {
        let pk = self.public_key();
        IdentitySummary {
            kind: match self {
                Self::Local(_) => IdentityKind::Local,
                Self::ReadOnly(_) => IdentityKind::ReadOnly,
                Self::Remote(_) => IdentityKind::Remote,
            },
            pubkey: pk.to_hex(),
            npub: npub(&pk),
        }
    }
}

impl std::fmt::Debug for LoadedIdentity {
    // Never print key material.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = self.summary();
        write!(f, "LoadedIdentity({:?}, {})", s.kind, s.npub)
    }
}

pub fn npub(pk: &PublicKey) -> String {
    pk.to_bech32()
        .expect("bech32 encoding of a valid public key")
}

/// Accepts `npub1…`, `nprofile1…` or 64-char hex, optionally prefixed `nostr:`,
/// surrounding whitespace ignored. Anything else is `INVALID_KEY`.
pub fn parse_public_key(input: &str) -> Result<PublicKey> {
    let s = input.trim();
    let s = s.strip_prefix("nostr:").unwrap_or(s);
    let invalid = || {
        SocialError::new(
            ErrorCode::InvalidKey,
            "That is not a Nostr public key (npub).",
        )
    };
    if s.starts_with("nprofile1") {
        return Nip19Profile::from_bech32(s)
            .map(|p| p.public_key)
            .map_err(|_| invalid());
    }
    if s.starts_with("npub1") {
        return PublicKey::from_bech32(s).map_err(|_| invalid());
    }
    if s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return PublicKey::from_hex(s).map_err(|_| invalid());
    }
    Err(invalid())
}

// ---- Relays, profiles, contacts ------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayEntry {
    /// Normalized by `relays::validate_relay_entry`.
    pub url: String,
    pub read: bool,
    pub write: bool,
    /// Local choice only; never included in a published relay list.
    #[serde(default)]
    pub private: bool,
    /// Per-relay consent to unencrypted traffic on a D5 LAN address.
    #[serde(default)]
    pub plaintext_confirmed: bool,
}

impl RelayEntry {
    pub fn public(url: impl Into<String>, read: bool, write: bool) -> Self {
        Self {
            url: url.into(),
            read,
            write,
            private: false,
            plaintext_confirmed: false,
        }
    }
}

/// Display fields from a kind-0 event, each trimmed and truncated to its limit.
/// `nip05` is the claimed identifier only; phase 1 never verifies it.
/// Pictures/banners/lud16 are deliberately not carried (no remote image loads).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileView {
    pub name: Option<String>,
    pub display_name: Option<String>,
    pub about: Option<String>,
    pub nip05: Option<String>,
}

/// Per field: `None` = leave unchanged, `Some("")` = remove the key,
/// `Some(text)` = set (trimmed). Unknown keys in the existing kind-0 are kept.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProfileEdit {
    pub name: Option<String>,
    pub display_name: Option<String>,
    pub about: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    pub pubkey: String,
    pub npub: String,
    pub petname: Option<String>,
    pub relay_hint: Option<String>,
    pub profile: Option<ProfileView>,
    /// This person's newest follow list (seen at the last sync) follows the owner.
    /// A contact with `follows_me` is a friend (a mutual follow).
    #[serde(default)]
    pub follows_me: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SocialSnapshot {
    /// Owner public key, hex.
    pub owner: String,
    pub own_profile: Option<ProfileView>,
    /// In follow-list order.
    pub contacts: Vec<Contact>,
    /// People who follow the owner but whom the owner does not follow ("Add back").
    /// `follows_me` is always true here; petname and relay hint are empty.
    #[serde(default)]
    pub followers: Vec<Contact>,
    /// Private entries only in private-only mode; otherwise the M2 list plus private relays.
    pub relays: Vec<RelayEntry>,
    /// Unix seconds of the last sync where at least one relay answered.
    pub synced_at: Option<u64>,
    /// True once a kind-10002 for the owner has been seen or published.
    pub relay_list_published: bool,
    /// Local choice to contact only explicitly private relays.
    pub private_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayFailure {
    pub url: String,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    pub snapshot: SocialSnapshot,
    pub answered: Vec<String>,
    pub failed: Vec<RelayFailure>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishReport {
    pub snapshot: SocialSnapshot,
    pub accepted_by: Vec<String>,
    pub rejected_by: Vec<RelayFailure>,
}

// ---- Configuration --------------------------------------------------------

#[derive(Debug, Clone)]
pub struct SocialConfig {
    /// Holds identity.json, social-snapshot.json and relay-privacy.json. Must be absolute.
    pub data_dir: PathBuf,
    /// Used until the owner has a relay list (published or chosen locally).
    pub default_relays: Vec<RelayEntry>,
    /// Extra read-only relays queried for kinds 0, 3 and 10002 (indexers).
    pub discovery_relays: Vec<String>,
    /// Bound on every fetch and publish.
    pub timeout: Duration,
    /// Allow `ws://127.0.0.1` / `ws://localhost` relays. Tests only; false in production.
    pub allow_loopback_ws: bool,
    /// Bound on every remote-signer request. `SIGNER_TIMEOUT` in production.
    pub signer_timeout: Duration,
}

pub const DEFAULT_RELAYS: [&str; 3] = [
    "wss://relay.damus.io",
    "wss://nos.lol",
    "wss://relay.primal.net",
];
pub const DISCOVERY_RELAYS: [&str; 1] = ["wss://purplepag.es"];

impl SocialConfig {
    pub fn production(data_dir: PathBuf) -> Self {
        Self {
            data_dir,
            default_relays: DEFAULT_RELAYS
                .iter()
                .map(|u| RelayEntry::public(*u, true, true))
                .collect(),
            discovery_relays: DISCOVERY_RELAYS.iter().map(|u| (*u).to_string()).collect(),
            timeout: Duration::from_secs(8),
            allow_loopback_ws: false,
            signer_timeout: SIGNER_TIMEOUT,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_public_key_forms() {
        let keys = Keys::generate();
        let pk = keys.public_key();
        let n = npub(&pk);
        assert_eq!(parse_public_key(&n).unwrap(), pk);
        assert_eq!(parse_public_key(&format!("  nostr:{n} ")).unwrap(), pk);
        assert_eq!(parse_public_key(&pk.to_hex()).unwrap(), pk);
        let nprofile = Nip19Profile::new(pk, []).to_bech32().unwrap();
        assert_eq!(parse_public_key(&nprofile).unwrap(), pk);
        for bad in ["", "npub1", "nsec1abc", &pk.to_hex()[..63], "zz"] {
            assert_eq!(
                parse_public_key(bad).unwrap_err().code,
                ErrorCode::InvalidKey
            );
        }
    }

    #[test]
    fn debug_hides_secret() {
        let keys = Keys::generate();
        let secret_hex = keys.secret_key().to_secret_hex();
        let dbg = format!("{:?}", LoadedIdentity::Local(keys));
        assert!(!dbg.contains(&secret_hex));
    }
}
