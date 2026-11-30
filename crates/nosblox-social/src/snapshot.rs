//! Persisted social state and pure event interpretation (task T2). No network.
//!
//! File: `<data_dir>/social-snapshot.json`, written with `util::write_atomic`.

use crate::relays::{validate_relay_entry, validate_relay_list, validate_relay_url};
use crate::{
    Contact, ErrorCode, MAX_ABOUT_CHARS, MAX_CONTACTS, MAX_CONTACTS_EVENT_BYTES, MAX_FOLLOWERS,
    MAX_METADATA_EVENT_BYTES, MAX_NAME_CHARS, MAX_NIP05_CHARS, MAX_PETNAME_CHARS,
    MAX_RELAY_LIST_EVENT_BYTES, MAX_RELAYS, ProfileView, RelayEntry, Result, SocialConfig,
    SocialError, SocialSnapshot, npub,
};
use nostr::event::{Event, Kind};
use nostr::key::PublicKey;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

pub const SNAPSHOT_FILE: &str = "social-snapshot.json";
pub const RELAY_PRIVACY_FILE: &str = "relay-privacy.json";

/// Routing consent is separate from the disposable, quarantinable event cache.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RelayPrivacy {
    pub version: u32,
    pub private_only: bool,
    pub private_relays: Vec<RelayEntry>,
}

impl Default for RelayPrivacy {
    fn default() -> Self {
        Self {
            version: 1,
            private_only: false,
            private_relays: Vec::new(),
        }
    }
}

pub struct RelayPrivacyStore {
    path: PathBuf,
}

impl RelayPrivacyStore {
    pub fn new(data_dir: &std::path::Path) -> Self {
        Self {
            path: data_dir.join(RELAY_PRIVACY_FILE),
        }
    }

    /// Only an absent file permits defaults. Never quarantine or reset consent.
    pub fn load(&self, allow_loopback_ws: bool) -> Result<RelayPrivacy> {
        let unreadable = || {
            SocialError::new(
                ErrorCode::Io,
                "Your relay privacy settings could not be read, so nothing was contacted.",
            )
        };
        let Some(bytes) = stored_bytes(&self.path).map_err(|_| unreadable())? else {
            return Ok(RelayPrivacy::default());
        };
        let mut privacy: RelayPrivacy = serde_json::from_slice(&bytes).map_err(|_| unreadable())?;
        if privacy.version != 1 || privacy.private_relays.len() > MAX_RELAYS {
            return Err(unreadable());
        }
        let mut urls = BTreeSet::new();
        for relay in &mut privacy.private_relays {
            if !relay.private || (!relay.read && !relay.write) {
                return Err(unreadable());
            }
            relay.url = validate_relay_entry(relay, allow_loopback_ws).map_err(|_| unreadable())?;
            if !urls.insert(relay.url.clone()) {
                return Err(unreadable());
            }
        }
        if privacy.private_only {
            validate_relay_list(&privacy.private_relays, allow_loopback_ws)
                .map_err(|_| unreadable())?;
        }
        Ok(privacy)
    }

    pub fn save(&self, privacy: &RelayPrivacy) -> Result<()> {
        let bytes = serde_json::to_vec(privacy).map_err(|_| {
            SocialError::new(
                ErrorCode::Internal,
                "Could not save relay privacy settings.",
            )
        })?;
        crate::util::write_atomic(&self.path, &bytes)
    }
}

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
    /// People whose newest follow list follows the owner, keyed by hex pubkey, with
    /// that list's `created_at`. Replaced at each sync that a relay answered.
    #[serde(default)]
    pub followers: BTreeMap<String, u64>,
}

impl StoredSocial {
    pub fn empty(owner: &PublicKey) -> Self {
        Self {
            version: 1,
            owner: owner.to_hex(),
            contacts_event: None,
            metadata_event: None,
            relay_list_event: None,
            local_relays: None,
            profiles: BTreeMap::new(),
            synced_at: None,
            followers: BTreeMap::new(),
        }
    }

    /// Considers one received event. Accepts it only if: the signature verifies;
    /// it is within the size limit for its kind; and it is (a) the owner's kind 0,
    /// 3 or 10002 strictly newer than the stored one (equal `created_at`: keep the
    /// lower event id, per NIP-01), or (b) a kind 0 from a pubkey in the current
    /// follow list, newer than the cached profile. Returns true if state changed.
    pub fn offer(&mut self, event: &Event) -> bool {
        let limit = match event.kind {
            Kind::Metadata => MAX_METADATA_EVENT_BYTES,
            Kind::ContactList => MAX_CONTACTS_EVENT_BYTES,
            Kind::RelayList => MAX_RELAY_LIST_EVENT_BYTES,
            _ => return false,
        };
        if event.as_json().len() > limit || event.verify().is_err() {
            return false;
        }
        let pubkey = event.pubkey.to_hex();
        if pubkey == self.owner {
            let slot = match event.kind {
                Kind::Metadata => &mut self.metadata_event,
                Kind::ContactList => &mut self.contacts_event,
                Kind::RelayList => &mut self.relay_list_event,
                _ => unreachable!(),
            };
            if slot.as_ref().is_some_and(|old| {
                event.created_at < old.created_at
                    || (event.created_at == old.created_at && event.id >= old.id)
            }) {
                return false;
            }
            *slot = Some(event.clone());
            if event.kind == Kind::ContactList {
                self.prune_profiles();
            }
            true
        } else if event.kind == Kind::Metadata && self.profile_wanted(&pubkey) {
            if self
                .profiles
                .get(&pubkey)
                .is_some_and(|old| event.created_at.as_secs() <= old.created_at)
            {
                return false;
            }
            let Some(profile) = profile_from_metadata(event) else {
                return false;
            };
            self.profiles.insert(
                pubkey,
                CachedProfile {
                    created_at: event.created_at.as_secs(),
                    profile,
                },
            );
            true
        } else {
            false
        }
    }

    /// First valid public source (published, local, default), followed by private
    /// relays. Private-only mode has no public fallback. Private duplicates win.
    pub fn effective_relays(
        &self,
        config: &SocialConfig,
        privacy: &RelayPrivacy,
    ) -> Vec<RelayEntry> {
        self.relays_in_use(config, privacy, true)
    }

    /// S7.2: the relays the player added themselves: the published or saved
    /// list in use, plus private relays. Default relays are never included.
    pub fn own_relays(&self, config: &SocialConfig, privacy: &RelayPrivacy) -> Vec<RelayEntry> {
        self.relays_in_use(config, privacy, false)
    }

    fn relays_in_use(
        &self,
        config: &SocialConfig,
        privacy: &RelayPrivacy,
        defaults: bool,
    ) -> Vec<RelayEntry> {
        let private = privacy
            .private_relays
            .iter()
            .filter(|relay| relay.private)
            .cloned();
        if privacy.private_only {
            return private.collect();
        }
        let published = self
            .relay_list_event
            .as_ref()
            .map(|event| relays_from_event_with(event, config.allow_loopback_ws))
            .unwrap_or_default();
        let mut result = Vec::new();
        for (source, default) in [
            (published.as_slice(), false),
            (self.local_relays.as_deref().unwrap_or_default(), false),
            (config.default_relays.as_slice(), true),
        ] {
            result = source
                .iter()
                .filter_map(|relay| {
                    validate_relay_url(&relay.url, config.allow_loopback_ws)
                        .ok()
                        .map(|url| RelayEntry {
                            url,
                            ..relay.clone()
                        })
                })
                .collect();
            if !result.is_empty() {
                if default && !defaults {
                    result.clear();
                }
                break;
            }
        }
        for relay in private {
            result.retain(|existing| existing.url != relay.url);
            result.push(relay);
        }
        result
    }

    /// Contacts and followers: the people whose kind-0 profile is cached.
    fn profile_wanted(&self, pubkey: &str) -> bool {
        self.followers.contains_key(pubkey)
            || self.contacts_event.as_ref().is_some_and(|contacts| {
                contacts_from_event(contacts)
                    .iter()
                    .any(|(pk, _, _)| pk.to_hex() == pubkey)
            })
    }

    /// Replaces the follower set from kind-3 lists fetched with `#p` = owner.
    /// Each event must verify, fit the size limit, be the author's newest seen in
    /// this batch, and really list the owner. Relays keep only an author's newest
    /// kind 3, so an author missing from the batch no longer follows the owner.
    pub fn set_followers(&mut self, events: &[Event]) {
        let Ok(owner) = PublicKey::from_hex(&self.owner) else {
            return;
        };
        let mut newest: BTreeMap<String, &Event> = BTreeMap::new();
        for event in events {
            if event.kind != Kind::ContactList
                || event.pubkey == owner
                || event.as_json().len() > MAX_CONTACTS_EVENT_BYTES
                || event.verify().is_err()
            {
                continue;
            }
            let slot = newest.entry(event.pubkey.to_hex()).or_insert(event);
            if event.created_at > slot.created_at
                || (event.created_at == slot.created_at && event.id < slot.id)
            {
                *slot = event;
            }
        }
        self.followers = newest
            .into_iter()
            .filter(|(_, event)| {
                contacts_from_event(event)
                    .iter()
                    .any(|(pk, _, _)| *pk == owner)
            })
            .map(|(pk, event)| (pk, event.created_at.as_secs()))
            .take(MAX_FOLLOWERS)
            .collect();
        self.prune_profiles();
    }

    /// Public view for the UI. Contacts in follow-list order, each with its cached profile.
    pub fn to_snapshot(&self, config: &SocialConfig, privacy: &RelayPrivacy) -> SocialSnapshot {
        SocialSnapshot {
            owner: self.owner.clone(),
            own_profile: self.metadata_event.as_ref().and_then(profile_from_metadata),
            contacts: self
                .contacts_event
                .as_ref()
                .map(contacts_from_event)
                .unwrap_or_default()
                .into_iter()
                .map(|(pk, relay_hint, petname)| Contact {
                    pubkey: pk.to_hex(),
                    npub: npub(&pk),
                    petname,
                    relay_hint,
                    profile: self.profiles.get(&pk.to_hex()).map(|p| p.profile.clone()),
                    follows_me: self.followers.contains_key(&pk.to_hex()),
                })
                .collect(),
            followers: {
                let followed: BTreeSet<String> = self
                    .contacts_event
                    .as_ref()
                    .map(contacts_from_event)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(pk, _, _)| pk.to_hex())
                    .collect();
                self.followers
                    .keys()
                    .filter(|pk| !followed.contains(*pk))
                    .filter_map(|pk| PublicKey::from_hex(pk).ok())
                    .map(|pk| Contact {
                        pubkey: pk.to_hex(),
                        npub: npub(&pk),
                        petname: None,
                        relay_hint: None,
                        profile: self.profiles.get(&pk.to_hex()).map(|p| p.profile.clone()),
                        follows_me: true,
                    })
                    .collect()
            },
            relays: self.effective_relays(config, privacy),
            synced_at: self.synced_at,
            relay_list_published: self.relay_list_event.is_some(),
            private_only: privacy.private_only,
        }
    }

    pub(crate) fn prune_profiles(&mut self) {
        let contacts: BTreeSet<_> = self
            .contacts_event
            .as_ref()
            .map(contacts_from_event)
            .unwrap_or_default()
            .into_iter()
            .map(|(pk, _, _)| pk.to_hex())
            .collect();
        let followers = &self.followers;
        self.profiles
            .retain(|pk, _| contacts.contains(pk) || followers.contains_key(pk));
    }
}

/// Follow list from a kind-3: `p` tags in order, invalid pubkeys skipped,
/// duplicates removed (first kept), at most MAX_CONTACTS. Tuple: (pubkey,
/// relay hint if a valid relay URL, petname truncated to MAX_PETNAME_CHARS).
pub fn contacts_from_event(event: &Event) -> Vec<(PublicKey, Option<String>, Option<String>)> {
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    for tag in event.tags.iter() {
        let values = tag.as_slice();
        if values.first().map(String::as_str) != Some("p") {
            continue;
        }
        let Some(pk) = values.get(1).and_then(|v| PublicKey::from_hex(v).ok()) else {
            continue;
        };
        if !seen.insert(pk) {
            continue;
        }
        let relay = values
            .get(2)
            .and_then(|v| validate_relay_url(v, false).ok());
        let petname = values
            .get(3)
            .map(|v| v.chars().take(MAX_PETNAME_CHARS).collect());
        result.push((pk, relay, petname));
        if result.len() == MAX_CONTACTS {
            break;
        }
    }
    result
}

/// Display fields from a kind-0 content JSON object; non-object or invalid JSON
/// gives None. Strings trimmed, control characters removed, truncated to limits;
/// empty becomes None. Reads `display_name`, falling back to `displayName`.
pub fn profile_from_metadata(event: &Event) -> Option<ProfileView> {
    let value: serde_json::Value = serde_json::from_str(&event.content).ok()?;
    let object = value.as_object()?;
    let field = |key: &str, max, newline| {
        object
            .get(key)
            .and_then(|v| v.as_str())
            .and_then(|s| display_string(s, max, newline))
    };
    Some(ProfileView {
        name: field("name", MAX_NAME_CHARS, false),
        display_name: field("display_name", MAX_NAME_CHARS, false)
            .or_else(|| field("displayName", MAX_NAME_CHARS, false)),
        about: field("about", MAX_ABOUT_CHARS, true),
        nip05: field("nip05", MAX_NIP05_CHARS, false),
    })
}

fn display_string(value: &str, max: usize, newline: bool) -> Option<String> {
    let cleaned: String = value
        .chars()
        .filter(|c| !c.is_control() || (newline && *c == '\n'))
        .collect();
    let trimmed: String = cleaned.trim().chars().take(max).collect();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// NIP-65 `r` tags: marker "read" / "write" / none (= both). Invalid URLs
/// skipped (production rules: wss only), duplicates merged, at most MAX_RELAYS.
pub fn relays_from_event(event: &Event) -> Vec<RelayEntry> {
    relays_from_event_with(event, false)
}

pub(crate) fn relays_from_event_with(event: &Event, allow_loopback_ws: bool) -> Vec<RelayEntry> {
    let mut result: Vec<RelayEntry> = Vec::new();
    for tag in event.tags.iter() {
        let values = tag.as_slice();
        if values.first().map(String::as_str) != Some("r") {
            continue;
        }
        let Some(url) = values
            .get(1)
            .and_then(|v| validate_relay_url(v, allow_loopback_ws).ok())
        else {
            continue;
        };
        let (read, write) = match values.get(2).map(String::as_str) {
            None => (true, true),
            Some("read") => (true, false),
            Some("write") => (false, true),
            _ => continue,
        };
        if let Some(existing) = result.iter_mut().find(|r| r.url == url) {
            existing.read |= read;
            existing.write |= write;
        } else if result.len() < MAX_RELAYS {
            result.push(RelayEntry::public(url, read, write));
        }
    }
    result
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
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(StoredSocial::empty(owner));
            }
            Err(e) => return Err(e.into()),
        };
        if let Ok(mut state) = serde_json::from_slice::<StoredSocial>(&bytes) {
            let valid_event = |event: &Option<Event>, kind| {
                event
                    .as_ref()
                    .is_none_or(|e| e.pubkey == *owner && e.kind == kind && e.verify().is_ok())
            };
            if state.version == 1
                && state.owner == owner.to_hex()
                && valid_event(&state.contacts_event, Kind::ContactList)
                && valid_event(&state.metadata_event, Kind::Metadata)
                && valid_event(&state.relay_list_event, Kind::RelayList)
            {
                state.prune_profiles();
                return Ok(state);
            }
        }
        let corrupt = self.path.with_file_name(format!(
            "{SNAPSHOT_FILE}.corrupt-{}",
            crate::util::unix_now()
        ));
        fs::rename(&self.path, corrupt)?;
        Ok(StoredSocial::empty(owner))
    }

    pub fn save(&self, state: &StoredSocial) -> Result<()> {
        let bytes = serde_json::to_vec(state).map_err(|_| {
            SocialError::new(ErrorCode::Internal, "Could not save the social snapshot.")
        })?;
        crate::util::write_atomic(&self.path, &bytes)
    }

    /// Enter/stay private-only: privacy first, so a crash cannot restore public
    /// routing. Exit: snapshot first, privacy last, so public routing is enabled
    /// only after the corresponding snapshot is committed. Other saves also
    /// write privacy first, retaining newly private URLs independently of cache.
    /// If the second write fails, restore the exact previous first file.
    pub(crate) fn save_relays(
        &self,
        state: &StoredSocial,
        privacy_store: &RelayPrivacyStore,
        previous: &RelayPrivacy,
        privacy: &RelayPrivacy,
    ) -> Result<()> {
        let exiting = previous.private_only && !privacy.private_only;
        let first_path = if exiting {
            &self.path
        } else {
            &privacy_store.path
        };
        let previous_bytes = stored_bytes(first_path)?;
        if exiting {
            self.save(state)?;
        } else {
            privacy_store.save(privacy)?;
        }
        let result = if exiting {
            privacy_store.save(privacy)
        } else {
            self.save(state)
        };
        if result.is_err() {
            match previous_bytes {
                Some(bytes) => crate::util::write_atomic(first_path, &bytes)?,
                None => crate::util::remove_if_exists(first_path)?,
            }
        }
        result
    }
}

fn stored_bytes(path: &std::path::Path) -> Result<Option<Vec<u8>>> {
    // A dangling symlink is present but unreadable, never a missing settings file.
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(Some(fs::read(path)?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nostr::event::{EventBuilder, FinalizeEvent, Tag};
    use nostr::key::Keys;
    use nostr::types::Timestamp;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn tag(values: &[&str]) -> Tag {
        Tag::parse(values.iter().copied()).unwrap()
    }
    fn event(keys: &Keys, kind: Kind, time: u64, content: &str, tags: Vec<Tag>) -> Event {
        EventBuilder::new(kind, content)
            .tags(tags)
            .custom_created_at(Timestamp::from_secs(time))
            .finalize(keys)
            .unwrap()
    }

    #[test]
    fn followers_are_newest_lists_naming_the_owner_and_mark_friends() {
        let owner = Keys::generate();
        let friend = Keys::generate();
        let fan = Keys::generate();
        let gone = Keys::generate();
        let me = owner.public_key().to_hex();
        let names = |keys: &Keys, time: u64, who: &[&str]| {
            event(
                keys,
                Kind::ContactList,
                time,
                "",
                who.iter().map(|pk| tag(&["p", pk])).collect(),
            )
        };
        let mut stored = StoredSocial::empty(&owner.public_key());
        assert!(stored.offer(&names(&owner, 5, &[&friend.public_key().to_hex()])));
        // Same id and signature, changed time: the signature no longer verifies.
        let mut forged = names(&gone, 9, &[&me]);
        forged.created_at = Timestamp::from_secs(10);
        stored.set_followers(&[
            names(&friend, 3, &[&me]),
            names(&fan, 4, &[&me]),
            // Newest list of `gone` no longer names the owner.
            names(&gone, 2, &[&me]),
            names(&gone, 7, &[]),
            // The owner's own list and a bad signature never count.
            names(&owner, 9, &[&me]),
            forged,
        ]);
        assert_eq!(
            stored.followers.keys().cloned().collect::<BTreeSet<_>>(),
            [friend.public_key().to_hex(), fan.public_key().to_hex()].into()
        );
        let view = stored.to_snapshot(
            &SocialConfig::production(std::env::temp_dir()),
            &RelayPrivacy::default(),
        );
        assert_eq!(view.contacts.len(), 1);
        assert!(view.contacts[0].follows_me);
        assert_eq!(view.followers.len(), 1);
        assert_eq!(view.followers[0].pubkey, fan.public_key().to_hex());
        // A follower's profile is cached for the Add back row.
        assert!(stored.offer(&event(&fan, Kind::Metadata, 1, r#"{"name":"Fan"}"#, vec![])));
        stored.set_followers(&[]);
        assert!(stored.followers.is_empty() && stored.profiles.is_empty());
    }

    #[test]
    fn contact_order_deduplication_and_fields() {
        let keys = Keys::generate();
        let a = Keys::generate().public_key();
        let b = Keys::generate().public_key();
        let long = "é".repeat(MAX_PETNAME_CHARS + 1);
        let e = event(
            &keys,
            Kind::ContactList,
            1,
            "",
            vec![
                tag(&["p", &a.to_hex(), "wss://A/", &long]),
                tag(&["p", "invalid"]),
                tag(&["p", &a.to_hex(), "wss://b", "second"]),
                tag(&["p", &b.to_hex(), "https://x"]),
            ],
        );
        let got = contacts_from_event(&e);
        assert_eq!(got.len(), 2);
        assert_eq!(
            got[0],
            (
                a,
                Some("wss://a".into()),
                Some("é".repeat(MAX_PETNAME_CHARS))
            )
        );
        assert_eq!(got[1], (b, None, None));
    }

    #[test]
    fn contacts_are_capped() {
        let keys = Keys::generate();
        let tags = (0..=MAX_CONTACTS)
            .map(|i| {
                let mut bytes = [0u8; 32];
                bytes[..8].copy_from_slice(&(i as u64).to_le_bytes());
                Tag::public_key(PublicKey::from_byte_array(bytes))
            })
            .collect();
        let e = event(&keys, Kind::ContactList, 1, "", tags);
        assert_eq!(contacts_from_event(&e).len(), MAX_CONTACTS);
    }

    #[test]
    fn metadata_object_limits_controls_and_legacy_name() {
        let keys = Keys::generate();
        for content in ["null", "[]", "3", "not json"] {
            assert!(
                profile_from_metadata(&event(&keys, Kind::Metadata, 1, content, vec![])).is_none()
            );
        }
        let content = serde_json::json!({"name": "é".repeat(65), "displayName": " Old\u{0}\nName ",
            "about": format!("  first\nsecond\t{}  ", "a".repeat(501)), "nip05": "z".repeat(129)})
        .to_string();
        let got =
            profile_from_metadata(&event(&keys, Kind::Metadata, 1, &content, vec![])).unwrap();
        assert_eq!(got.name.unwrap().chars().count(), MAX_NAME_CHARS);
        assert_eq!(got.display_name.as_deref(), Some("OldName"));
        assert_eq!(got.about.as_ref().unwrap().chars().count(), MAX_ABOUT_CHARS);
        assert!(got.about.unwrap().starts_with("first\nsecond"));
        assert_eq!(got.nip05.unwrap().len(), MAX_NIP05_CHARS);
        let got = profile_from_metadata(&event(
            &keys,
            Kind::Metadata,
            1,
            r#"{"name":" \t ","display_name":"New","displayName":"Old"}"#,
            vec![],
        ))
        .unwrap();
        assert_eq!(got.name, None);
        assert_eq!(got.display_name.as_deref(), Some("New"));
    }

    #[test]
    fn relay_markers_merge_cap_and_loopback_policy() {
        let keys = Keys::generate();
        let mut tags = vec![
            tag(&["r", "wss://A/", "read"]),
            tag(&["r", "wss://a", "write"]),
            tag(&["r", "wss://b"]),
            tag(&["r", "wss://c", "write"]),
            tag(&["r", "wss://d", "other"]),
            tag(&["r", "https://x"]),
            tag(&["r", "ws://127.0.0.1:1234"]),
        ];
        let e = event(&keys, Kind::RelayList, 1, "", tags.clone());
        let got = relays_from_event(&e);
        assert_eq!(got.len(), 3);
        assert!(got[0].read && got[0].write);
        assert!(got[1].read && got[1].write);
        assert!(!got[2].read && got[2].write);
        assert_eq!(relays_from_event_with(&e, true).len(), 4);
        tags.extend((0..20).map(|i| tag(&["r", &format!("wss://r{i}")])));
        assert_eq!(
            relays_from_event(&event(&keys, Kind::RelayList, 1, "", tags)).len(),
            MAX_RELAYS
        );
    }

    #[test]
    fn effective_relays_loopback_and_empty_published_fallback() {
        let keys = Keys::generate();
        let mut state = StoredSocial::empty(&keys.public_key());
        let mut config = SocialConfig::production(std::env::temp_dir());
        state.offer(&event(
            &keys,
            Kind::RelayList,
            1,
            "",
            vec![tag(&["r", "ws://127.0.0.1:1234"])],
        ));
        let privacy = RelayPrivacy::default();
        assert_eq!(
            state.effective_relays(&config, &privacy),
            config.default_relays
        );
        let local = vec![RelayEntry::public("wss://local.example", true, true)];
        state.local_relays = Some(local.clone());
        assert_eq!(state.to_snapshot(&config, &privacy).relays, local);
        config.allow_loopback_ws = true;
        assert_eq!(
            state.to_snapshot(&config, &privacy).relays[0].url,
            "ws://127.0.0.1:1234"
        );
        assert!(state.to_snapshot(&config, &privacy).relay_list_published);
    }

    #[test]
    fn private_only_ignores_public_sources_and_offers_until_the_mode_is_left() {
        let keys = Keys::generate();
        let mut state = StoredSocial::empty(&keys.public_key());
        let mut config = SocialConfig::production(std::env::temp_dir());
        let default = RelayEntry::public("wss://default.test", true, true);
        let local = RelayEntry::public("wss://local.test", true, true);
        let private = vec![
            RelayEntry {
                private: true,
                ..RelayEntry::public("wss://private-read.test", true, false)
            },
            RelayEntry {
                private: true,
                plaintext_confirmed: true,
                ..RelayEntry::public("ws://192.168.1.1", false, true)
            },
        ];
        config.default_relays = vec![default.clone()];
        state.local_relays = Some(vec![local.clone()]);
        let mut privacy = RelayPrivacy {
            private_relays: private.clone(),
            private_only: true,
            version: 1,
        };
        assert!(state.offer(&event(
            &keys,
            Kind::RelayList,
            1,
            "",
            vec![tag(&["r", "wss://published.test"])],
        )));
        assert_eq!(state.effective_relays(&config, &privacy), private);
        let offered = event(
            &keys,
            Kind::RelayList,
            2,
            "",
            vec![tag(&["r", "wss://later.test"])],
        );
        assert!(state.offer(&offered));
        assert_eq!(state.relay_list_event.as_ref(), Some(&offered));
        assert_eq!(state.effective_relays(&config, &privacy), private);
        assert!(state.to_snapshot(&config, &privacy).private_only);

        privacy.private_only = false;
        let mut expected = vec![RelayEntry::public("wss://later.test", true, true)];
        expected.extend(private.clone());
        assert_eq!(state.effective_relays(&config, &privacy), expected);
        assert!(!state.to_snapshot(&config, &privacy).private_only);
        state.relay_list_event = None;
        let mut expected = vec![local];
        expected.extend(private.clone());
        assert_eq!(state.effective_relays(&config, &privacy), expected);
        state.local_relays = None;
        let mut expected = vec![default];
        expected.extend(private);
        assert_eq!(state.effective_relays(&config, &privacy), expected);
    }

    #[test]
    fn private_only_has_no_public_fallback_even_without_private_entries() {
        let keys = Keys::generate();
        let state = StoredSocial::empty(&keys.public_key());
        let mut privacy = RelayPrivacy {
            private_only: true,
            ..Default::default()
        };
        let config = SocialConfig::production(std::env::temp_dir());
        assert!(state.effective_relays(&config, &privacy).is_empty());
        // A misplaced public entry in stored local data must not widen the mode.
        privacy.private_relays = config.default_relays.clone();
        assert!(state.effective_relays(&config, &privacy).is_empty());
    }

    #[test]
    fn effective_relays_filter_and_normalize_each_fallback_source() {
        let keys = Keys::generate();
        let mut state = StoredSocial::empty(&keys.public_key());
        let mut config = SocialConfig::production(std::env::temp_dir());
        let entry = |url: &str| RelayEntry::public(url, true, true);
        config.default_relays = vec![entry("invalid"), entry(" WSS://DEFAULT.EXAMPLE/ ")];
        state.local_relays = Some(vec![entry("ws://127.0.0.1:7777")]);
        assert_eq!(
            state.effective_relays(&config, &RelayPrivacy::default()),
            vec![entry("wss://default.example")]
        );
        state
            .local_relays
            .as_mut()
            .unwrap()
            .push(entry(" WSS://LOCAL.EXAMPLE/ "));
        assert_eq!(
            state.effective_relays(&config, &RelayPrivacy::default()),
            vec![entry("wss://local.example")]
        );
        state.offer(&event(
            &keys,
            Kind::RelayList,
            1,
            "",
            vec![
                tag(&["r", "https://invalid"]),
                tag(&["r", "WSS://EVENT.EXAMPLE/"]),
            ],
        ));
        assert_eq!(
            state.effective_relays(&config, &RelayPrivacy::default()),
            vec![entry("wss://event.example")]
        );
        state.relay_list_event = None;
        state.local_relays = None;
        config.default_relays = vec![entry("invalid")];
        assert!(
            state
                .effective_relays(&config, &RelayPrivacy::default())
                .is_empty()
        );
    }

    #[test]
    fn offer_owner_order_signature_size_and_foreign_events() {
        let keys = Keys::generate();
        for kind in [Kind::Metadata, Kind::ContactList, Kind::RelayList] {
            let mut state = StoredSocial::empty(&keys.public_key());
            let first = event(&keys, kind, 2, "{}", vec![]);
            assert!(state.offer(&first));
            assert!(!state.offer(&event(&keys, kind, 1, "{}", vec![])));
            assert!(!state.offer(&first));
            let equal = event(&keys, kind, 2, "different", vec![]);
            assert_eq!(state.offer(&equal), equal.id < first.id);
            assert!(state.offer(&event(&keys, kind, 3, "{}", vec![])));
            assert!(!state.offer(&event(&Keys::generate(), kind, 4, "{}", vec![])));
            let mut tampered = event(&keys, kind, 4, "{}", vec![]);
            tampered.content = "tampered".into();
            assert!(!state.offer(&tampered));
            let limit = if kind == Kind::ContactList {
                MAX_CONTACTS_EVENT_BYTES
            } else {
                MAX_METADATA_EVENT_BYTES
            };
            assert!(!state.offer(&event(&keys, kind, 4, &"x".repeat(limit), vec![])));
        }
    }

    #[test]
    fn equal_owner_timestamps_keep_the_lower_id_in_either_order() {
        let keys = Keys::generate();
        for kind in [Kind::Metadata, Kind::ContactList, Kind::RelayList] {
            let a = event(&keys, kind, 1, "a", vec![]);
            let b = event(&keys, kind, 1, "b", vec![]);
            let (low, high) = if a.id < b.id { (a, b) } else { (b, a) };
            let mut state = StoredSocial::empty(&keys.public_key());
            assert!(state.offer(&high));
            assert!(state.offer(&low));
            assert!(!state.offer(&high));
            let selected = match kind {
                Kind::Metadata => state.metadata_event,
                Kind::ContactList => state.contacts_event,
                _ => state.relay_list_event,
            };
            assert_eq!(selected.unwrap().id, low.id);
        }
    }

    #[test]
    fn contact_profiles_require_follows_and_prune_on_unfollow() {
        let keys = Keys::generate();
        let contact = Keys::generate();
        let mut state = StoredSocial::empty(&keys.public_key());
        let metadata = event(&contact, Kind::Metadata, 2, r#"{"name":"friend"}"#, vec![]);
        assert!(!state.offer(&metadata));
        assert!(state.offer(&event(
            &keys,
            Kind::ContactList,
            1,
            "",
            vec![Tag::public_key(contact.public_key())]
        )));
        assert!(state.offer(&metadata));
        assert!(!state.offer(&metadata));
        assert!(!state.offer(&event(&contact, Kind::Metadata, 1, "{}", vec![])));
        assert!(state.offer(&event(
            &contact,
            Kind::Metadata,
            3,
            r#"{"name":"new"}"#,
            vec![]
        )));
        let snapshot = state.to_snapshot(
            &SocialConfig::production(std::env::temp_dir()),
            &RelayPrivacy::default(),
        );
        assert_eq!(snapshot.contacts[0].npub, npub(&contact.public_key()));
        assert_eq!(
            snapshot.contacts[0]
                .profile
                .as_ref()
                .unwrap()
                .name
                .as_deref(),
            Some("new")
        );
        assert!(state.offer(&event(&keys, Kind::ContactList, 2, "", vec![])));
        assert!(state.profiles.is_empty());
    }

    struct TempDir(PathBuf);
    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "nosblox-snapshot-{}-{}-{}",
                std::process::id(),
                crate::util::unix_now(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn corrupt_and_mismatched_snapshots_are_quarantined() {
        let keys = Keys::generate();
        let owner = keys.public_key();
        for mode in 0..5 {
            let dir = TempDir::new();
            let store = SnapshotStore::new(&dir.0);
            assert_eq!(store.load(&owner).unwrap(), StoredSocial::empty(&owner));
            let mut state = StoredSocial::empty(&owner);
            match mode {
                0 => fs::write(&store.path, "invalid").unwrap(),
                1 => {
                    state.owner = Keys::generate().public_key().to_hex();
                    store.save(&state).unwrap();
                }
                2 => {
                    state.version = 2;
                    store.save(&state).unwrap();
                }
                3 => {
                    let mut e = event(&keys, Kind::Metadata, 1, "{}", vec![]);
                    e.content = "bad".into();
                    state.metadata_event = Some(e);
                    store.save(&state).unwrap();
                }
                _ => {
                    state.metadata_event =
                        Some(event(&Keys::generate(), Kind::Metadata, 1, "{}", vec![]));
                    store.save(&state).unwrap();
                }
            }
            assert_eq!(store.load(&owner).unwrap(), StoredSocial::empty(&owner));
            assert!(!store.path.exists());
            let names: Vec<_> = fs::read_dir(&dir.0)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            assert_eq!(names.len(), 1);
            assert!(names[0].starts_with("social-snapshot.json.corrupt-"));
        }
    }

    #[test]
    fn privacy_is_separate_and_old_snapshot_flags_are_ignored() {
        let keys = Keys::generate();
        let dir = TempDir::new();
        let store = SnapshotStore::new(&dir.0);
        let state = StoredSocial::empty(&keys.public_key());
        let privacy_store = RelayPrivacyStore::new(&dir.0);
        let privacy = RelayPrivacy {
            version: 1,
            private_only: true,
            private_relays: vec![RelayEntry {
                private: true,
                ..RelayEntry::public("wss://private.test", true, true)
            }],
        };
        privacy_store.save(&privacy).unwrap();
        store.save(&state).unwrap();
        assert_eq!(store.load(&keys.public_key()).unwrap(), state);
        let mut json: serde_json::Value =
            serde_json::from_slice(&fs::read(&store.path).unwrap()).unwrap();
        assert!(json.get("privateOnly").is_none());
        assert!(json.get("privateRelays").is_none());
        json["privateOnly"] = false.into();
        json["privateRelays"] = serde_json::json!([]);
        fs::write(&store.path, serde_json::to_vec(&json).unwrap()).unwrap();
        assert_eq!(store.load(&keys.public_key()).unwrap(), state);
        assert_eq!(privacy_store.load(false).unwrap(), privacy);
        fs::write(&store.path, "invalid").unwrap();
        assert_eq!(
            store.load(&keys.public_key()).unwrap(),
            StoredSocial::empty(&keys.public_key())
        );
        assert_eq!(privacy_store.load(false).unwrap(), privacy);
    }

    #[test]
    fn relay_save_failures_restore_the_first_file_when_entering_or_leaving() {
        let keys = Keys::generate();
        let private = RelayPrivacy {
            version: 1,
            private_only: true,
            private_relays: vec![RelayEntry {
                private: true,
                ..RelayEntry::public("wss://private.test", true, true)
            }],
        };
        for entering in [true, false] {
            for blocked_file in [SNAPSHOT_FILE, RELAY_PRIVACY_FILE] {
                let dir = TempDir::new();
                let store = SnapshotStore::new(&dir.0);
                let privacy_store = RelayPrivacyStore::new(&dir.0);
                let (previous, next_privacy) = if entering {
                    (RelayPrivacy::default(), private.clone())
                } else {
                    (private.clone(), RelayPrivacy::default())
                };
                let state = StoredSocial::empty(&keys.public_key());
                let mut next = state.clone();
                next.local_relays = Some(vec![RelayEntry::public("wss://public.test", true, true)]);
                store.save(&state).unwrap();
                privacy_store.save(&previous).unwrap();
                let snapshot_bytes = fs::read(&store.path).unwrap();
                let privacy_bytes = fs::read(&privacy_store.path).unwrap();
                let blocked = dir.0.join(blocked_file);
                fs::remove_file(&blocked).unwrap();
                fs::create_dir(&blocked).unwrap();
                let error = store
                    .save_relays(&next, &privacy_store, &previous, &next_privacy)
                    .unwrap_err();
                assert_eq!(error.code, ErrorCode::Io);
                if blocked_file == SNAPSHOT_FILE {
                    assert_eq!(fs::read(&privacy_store.path).unwrap(), privacy_bytes);
                } else {
                    assert_eq!(fs::read(&store.path).unwrap(), snapshot_bytes);
                }
                fs::remove_dir(&blocked).unwrap();
                let restored_bytes = if blocked_file == SNAPSHOT_FILE {
                    snapshot_bytes
                } else {
                    privacy_bytes
                };
                fs::write(&blocked, restored_bytes).unwrap();
                assert_eq!(privacy_store.load(false).unwrap(), previous);
                assert_eq!(store.load(&keys.public_key()).unwrap(), state);
            }
        }
    }

    #[test]
    fn store_round_trip_verifies_owner_events_and_keeps_profiles() {
        let keys = Keys::generate();
        let contact = Keys::generate();
        let dir = TempDir::new();
        let store = SnapshotStore::new(&dir.0);
        let mut state = StoredSocial::empty(&keys.public_key());
        state.offer(&event(
            &keys,
            Kind::ContactList,
            1,
            "",
            vec![Tag::public_key(contact.public_key())],
        ));
        state.offer(&event(&keys, Kind::Metadata, 1, "{}", vec![]));
        state.offer(&event(
            &keys,
            Kind::RelayList,
            1,
            "",
            vec![tag(&["r", "wss://a"])],
        ));
        state.offer(&event(
            &contact,
            Kind::Metadata,
            1,
            r#"{"name":"Friend"}"#,
            vec![],
        ));
        store.save(&state).unwrap();
        assert_eq!(store.load(&keys.public_key()).unwrap(), state);
    }
}
