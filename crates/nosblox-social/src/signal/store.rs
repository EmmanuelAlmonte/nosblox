//! Signal-only durable state. No social snapshot or social service access.

use super::{InviteBook, REPLAY_CAPACITY, ReplayEntry, SendReport, SignalMessage};
use crate::util::write_atomic;
use crate::{ErrorCode, MAX_RELAYS, Result, SocialError, parse_public_key};
use nostr::event::EventId;
use nostr::key::PublicKey;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const SIGNAL_STATE_FILE: &str = "signal-state.json";
pub const MAX_RECEIVED_MESSAGES: usize = 500;
pub const MAX_SENT_RECORDS: usize = 200;
const MAX_STATE_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StoredMessage {
    /// The authenticated sender, as lowercase public-key hex.
    pub sender: String,
    pub wrap_id: String,
    pub message: SignalMessage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SentRecord {
    pub message: SignalMessage,
    pub report: SendReport,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SavedReplay {
    sender: String,
    message_id: String,
    wrap_id: String,
    expires_at: u64,
}

impl SavedReplay {
    fn entry(&self) -> Result<ReplayEntry> {
        if !hex(&self.sender, 64) || !hex(&self.wrap_id, 64) || !hex(&self.message_id, 32) {
            return Err(corrupt());
        }
        Ok(ReplayEntry {
            sender: PublicKey::from_hex(&self.sender).map_err(|_| corrupt())?,
            message_id: self.message_id.clone(),
            wrap_id: EventId::from_hex(&self.wrap_id).map_err(|_| corrupt())?,
            expires_at: self.expires_at,
        })
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct StoredSignal {
    version: u8,
    owner: String,
    /// Monotonic expiry clock only. This is never a scanned-time cursor: every
    /// inbox sync must rescan its full window, including after SDK completion.
    pub high_water_now: u64,
    pub received: Vec<StoredMessage>,
    pub sent: Vec<SentRecord>,
    #[serde(default)]
    pub invites: InviteBook,
    replay: Vec<SavedReplay>,
}

impl StoredSignal {
    fn empty(owner: &PublicKey, now: u64) -> Self {
        Self {
            version: 1,
            owner: owner.to_hex(),
            high_water_now: now,
            received: vec![],
            sent: vec![],
            invites: InviteBook::default(),
            replay: vec![],
        }
    }

    pub fn replay_entries(&self) -> Result<Vec<ReplayEntry>> {
        self.replay.iter().map(SavedReplay::entry).collect()
    }

    pub fn set_replay(&mut self, entries: Vec<ReplayEntry>) {
        self.replay = entries
            .into_iter()
            .map(|entry| SavedReplay {
                sender: entry.sender.to_hex(),
                message_id: entry.message_id,
                wrap_id: entry.wrap_id.to_hex(),
                expires_at: entry.expires_at,
            })
            .collect();
    }

    /// Earlier snapshots stored presence alongside the durable inbox. Replay
    /// entries have no type, so identify them by the authenticated record's
    /// sender/message id or wrap id. Preserve unrelated replay protection.
    fn drop_presence(&mut self) -> bool {
        let mut message_ids = HashSet::new();
        let mut wrap_ids = HashSet::new();
        let before = (self.received.len(), self.sent.len(), self.replay.len());
        self.received.retain(|entry| {
            if matches!(entry.message, SignalMessage::Presence { .. }) {
                message_ids.insert((entry.sender.clone(), entry.message.id().to_owned()));
                wrap_ids.insert(entry.wrap_id.clone());
                false
            } else {
                true
            }
        });
        self.sent.retain(|entry| {
            if matches!(entry.message, SignalMessage::Presence { .. }) {
                message_ids.insert((self.owner.clone(), entry.message.id().to_owned()));
                false
            } else {
                true
            }
        });
        self.replay.retain(|entry| {
            !wrap_ids.contains(&entry.wrap_id)
                && !message_ids.contains(&(entry.sender.clone(), entry.message_id.clone()))
        });
        before != (self.received.len(), self.sent.len(), self.replay.len())
    }

    /// Expiry is the only reason to forget replay keys, even when the display
    /// history is capped or a sender is removed from the follow allowlist.
    pub fn prune(&mut self, now: u64) {
        self.high_water_now = self.high_water_now.max(now);
        let now = self.high_water_now;
        self.replay.retain(|entry| entry.expires_at > now);
        self.received
            .retain(|entry| entry.message.expires_at() > now);
        self.sent.retain(|entry| entry.message.expires_at() > now);
        self.received.sort_by(|a, b| {
            b.message
                .sent_at()
                .cmp(&a.message.sent_at())
                .then_with(|| a.wrap_id.cmp(&b.wrap_id))
        });
        self.sent.sort_by(|a, b| {
            b.message
                .sent_at()
                .cmp(&a.message.sent_at())
                .then_with(|| a.message.id().cmp(b.message.id()))
        });
        self.received.truncate(MAX_RECEIVED_MESSAGES);
        self.sent.truncate(MAX_SENT_RECORDS);
    }

    fn validate(&self, owner: &PublicKey) -> Result<()> {
        if self.version != 1
            || self.owner != owner.to_hex()
            || self.received.len() > MAX_RECEIVED_MESSAGES
            || self.sent.len() > MAX_SENT_RECORDS
            || self.replay.len() > REPLAY_CAPACITY
        {
            return Err(corrupt());
        }
        self.invites.validate().map_err(|_| corrupt())?;
        let entries = self.replay_entries()?;
        let mut message_ids = HashSet::new();
        let mut wrap_ids = HashSet::new();
        for entry in &entries {
            if !message_ids.insert((entry.sender, entry.message_id.clone()))
                || !wrap_ids.insert(entry.wrap_id)
            {
                return Err(corrupt());
            }
        }
        let mut received_ids = HashSet::new();
        for entry in &self.received {
            entry.message.validate().map_err(|_| corrupt())?;
            if !hex(&entry.sender, 64)
                || !hex(&entry.wrap_id, 64)
                || !received_ids.insert(entry.wrap_id.clone())
                || !entries.iter().any(|replay| {
                    replay.sender.to_hex() == entry.sender
                        && replay.wrap_id.to_hex() == entry.wrap_id
                        && replay.message_id == entry.message.id()
                        && replay.expires_at == entry.message.expires_at()
                })
            {
                return Err(corrupt());
            }
        }
        for entry in &self.sent {
            entry.message.validate().map_err(|_| corrupt())?;
            if entry.report.message_id != entry.message.id()
                || parse_public_key(&entry.report.recipient_npub).is_err()
                || entry.report.accepted_by.is_empty()
                || entry.report.accepted_by.len() + entry.report.rejected_by.len() > MAX_RELAYS
                || !matches!(
                    entry.report.inbox_source.as_str(),
                    "nip17" | "nip65" | "fallback" | "private"
                )
            {
                return Err(corrupt());
            }
        }
        Ok(())
    }
}

pub(super) struct SignalStore {
    path: PathBuf,
}

impl SignalStore {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            path: data_dir.join(SIGNAL_STATE_FILE),
        }
    }

    /// Corrupt state stays at its original path. Return whether startup must
    /// commit a pruned snapshot and its clock floor before exposing the service.
    pub fn load(&self, owner: &PublicKey, now: u64) -> Result<(StoredSignal, bool)> {
        let file = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok((StoredSignal::empty(owner, now), false));
            }
            Err(error) => return Err(error.into()),
        };
        let mut bytes = vec![];
        file.take(MAX_STATE_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_STATE_BYTES {
            return Err(corrupt());
        }
        let mut state: StoredSignal = serde_json::from_slice(&bytes).map_err(|_| corrupt())?;
        state.validate(owner)?;
        let removed_presence = state.drop_presence();
        let expired_invites = state.invites.expire(now.max(state.high_water_now));
        let changed = removed_presence
            || now > state.high_water_now
            || expired_invites > 0
            || state
                .replay
                .iter()
                .any(|e| e.expires_at <= state.high_water_now)
            || state
                .received
                .iter()
                .any(|e| e.message.expires_at() <= state.high_water_now)
            || state
                .sent
                .iter()
                .any(|e| e.message.expires_at() <= state.high_water_now);
        state.prune(now);
        Ok((state, changed))
    }

    pub fn save(&self, state: &StoredSignal) -> Result<()> {
        let mut snapshot = state.clone();
        snapshot.drop_presence();
        let bytes = serde_json::to_vec_pretty(&snapshot).map_err(|_| {
            SocialError::new(ErrorCode::Internal, "Signaling state could not be encoded.")
        })?;
        if bytes.len() as u64 > MAX_STATE_BYTES {
            return Err(SocialError::new(
                ErrorCode::Io,
                "Signaling state exceeds its storage limit.",
            ));
        }
        write_atomic(&self.path, &bytes)
    }
}

fn hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn corrupt() -> SocialError {
    SocialError::new(
        ErrorCode::SignalStateCorrupt,
        "Saved signaling state is invalid or belongs to another identity. The file was left in place.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signal::{
        HostedInvite, HostedInviteState, INVITE_CAPACITY, Join, MAX_INVITE_TTL_SECS,
        PendingRevocation, ReceivedInvite, ReceivedInviteState, SessionDescriptor, new_id,
    };
    use nostr::key::Keys;
    use serde_json::{Value, json};
    use std::fs;

    struct TempState(PathBuf);
    impl TempState {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("nosblox-s3b-store-{}", new_id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for TempState {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn valid_book(peer: PublicKey, now: u64) -> InviteBook {
        let descriptor = SessionDescriptor {
            session_id: "33333333333333333333333333333333".into(),
            package_id: "skycraft".into(),
            package_version: "0.1.2".into(),
            package_sha256: Some("a".repeat(64)),
            game_version: Some("1.7.104".into()),
            join: Join::Address {
                host: "192.168.1.20".into(),
                port: 25565,
            },
        };
        InviteBook {
            hosted: vec![HostedInvite {
                invite_id: "11111111111111111111111111111111".into(),
                invitee: peer,
                package_id: "skycraft".into(),
                package_version: "0.1.2".into(),
                package_sha256: Some("a".repeat(64)),
                created_at: now,
                expires_at: now + 86400,
                state: HostedInviteState::Invited,
            }],
            received: vec![ReceivedInvite {
                invite_id: "22222222222222222222222222222222".into(),
                host: peer,
                package_id: "skycraft".into(),
                package_version: "0.1.2".into(),
                package_sha256: Some("a".repeat(64)),
                note: Some("Join my game".into()),
                expires_at: now + 86400,
                state: ReceivedInviteState::Joinable {
                    descriptor,
                    session_expires_at: now + 43200,
                },
            }],
            pending_revocations: vec![PendingRevocation {
                host: peer,
                invite_id: "44444444444444444444444444444444".into(),
                keep_until: now + 86400,
            }],
        }
    }

    fn assert_corrupt_book(edit: impl FnOnce(&mut Value)) {
        let dir = TempState::new();
        let owner = Keys::generate().public_key();
        let now = 200_000;
        let mut state = StoredSignal::empty(&owner, now);
        state.invites = valid_book(Keys::generate().public_key(), now);
        let mut value = serde_json::to_value(state).unwrap();
        edit(&mut value["invites"]);
        let bytes = serde_json::to_vec(&value).unwrap();
        let store = SignalStore::new(&dir.0);
        fs::write(&store.path, &bytes).unwrap();
        // A later clock would prune valid state; corrupt state must fail first.
        let error = store.load(&owner, now + 100_000).err().unwrap();
        assert_eq!(error.code, ErrorCode::SignalStateCorrupt);
        assert_eq!(fs::read(&store.path).unwrap(), bytes);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }

    /// SL2 rule 5: a `Joined` saved before SL2 has no `sessionExpiresAt`. It loads,
    /// unchanged on disk, reads as ended (end time 0), and the new form is saved with
    /// the field in `Joinable`'s naming.
    #[test]
    fn joined_from_an_older_build_loads_and_reads_as_ended() {
        let dir = TempState::new();
        let store = SignalStore::new(&dir.0);
        let owner = Keys::generate().public_key();
        let now = 200_000;
        let mut state = StoredSignal::empty(&owner, now);
        state.invites = valid_book(Keys::generate().public_key(), now);
        state
            .invites
            .mark_joined("22222222222222222222222222222222", now)
            .unwrap();
        let mut value = serde_json::to_value(&state).unwrap();
        let saved = &mut value["invites"]["received"][0]["state"];
        assert_eq!(saved["state"], "joined");
        assert_eq!(saved["sessionExpiresAt"], now + 43200);
        saved.as_object_mut().unwrap().remove("sessionExpiresAt");
        let bytes = serde_json::to_vec(&value).unwrap();
        fs::write(&store.path, &bytes).unwrap();
        let (loaded, changed) = store.load(&owner, now).unwrap();
        assert!(!changed);
        assert_eq!(fs::read(&store.path).unwrap(), bytes);
        let entry = &loaded.invites.received[0];
        assert!(matches!(
            entry.state,
            ReceivedInviteState::Joined {
                session_expires_at: 0,
                ..
            }
        ));
        assert!(!entry.joined_live(now));
        assert!(entry.is_final(now));
        assert_eq!(entry.joinable_descriptor(now), None);
    }

    #[test]
    fn load_refuses_zero_port_without_changing_bytes() {
        assert_corrupt_book(|book| {
            book["received"][0]["state"]["descriptor"]["join"]["port"] = json!(0);
        });
    }

    #[test]
    fn port_lobby_descriptors_load_and_corruption_leaves_bytes_untouched() {
        let dir = TempState::new();
        let store = SignalStore::new(&dir.0);
        let owner = Keys::generate().public_key();
        let peer = Keys::generate().public_key();
        let now = 200_000;
        let mut state = StoredSignal::empty(&owner, now);
        state.invites = valid_book(peer, now);
        let ReceivedInviteState::Joinable { descriptor, .. } = &mut state.invites.received[0].state
        else {
            unreachable!()
        };
        descriptor.join = Join::PortLobby {
            host: "192.168.1.20".into(),
            port: 7777,
            code: "0123456789ABCDEFGHJK".into(),
            protocol: 1,
            rev: "a".repeat(40),
            prepared: "b".repeat(64),
        };
        let descriptor = descriptor.clone();
        let message = SignalMessage::Session {
            v: 1,
            id: "5".repeat(32),
            sent_at: now,
            expires_at: now + 43200,
            invite_id: state.invites.received[0].invite_id.clone(),
            descriptor,
        };
        state.received.push(StoredMessage {
            sender: peer.to_hex(),
            wrap_id: "6".repeat(64),
            message: message.clone(),
        });
        state.replay.push(SavedReplay {
            sender: peer.to_hex(),
            message_id: message.id().into(),
            wrap_id: "6".repeat(64),
            expires_at: message.expires_at(),
        });
        state.sent.push(SentRecord {
            message,
            report: SendReport {
                message_id: "5".repeat(32),
                recipient_npub: crate::npub(&peer),
                accepted_by: vec!["ws://192.168.1.20:7777".into()],
                rejected_by: vec![],
                inbox_source: "private".into(),
            },
        });
        for joined in [false, true] {
            if joined {
                state
                    .invites
                    .mark_joined("22222222222222222222222222222222", now)
                    .unwrap();
            }
            store.save(&state).unwrap();
            let original = fs::read(&store.path).unwrap();
            let (loaded, changed) = store.load(&owner, now).unwrap();
            assert!(!changed);
            assert_eq!(loaded.invites, state.invites);
            assert_eq!(loaded.received, state.received);
            assert_eq!(loaded.sent, state.sent);
            assert_eq!(fs::read(&store.path).unwrap(), original);
            for path in [
                "/invites/received/0/state/descriptor/join",
                "/received/0/message/descriptor/join",
                "/sent/0/message/descriptor/join",
            ] {
                for (field, bad) in [
                    ("host", json!("127.0.0.1")),
                    ("port", json!(0)),
                    ("code", json!("bad")),
                    ("protocol", json!(0)),
                    ("rev", json!("A".repeat(40))),
                    ("prepared", json!("g".repeat(64))),
                    ("extra", json!("unexpected")),
                ] {
                    let mut value: Value = serde_json::from_slice(&original).unwrap();
                    value.pointer_mut(path).unwrap()[field] = bad;
                    let bytes = serde_json::to_vec(&value).unwrap();
                    fs::write(&store.path, &bytes).unwrap();
                    // Even expired corrupt descriptors must fail before pruning.
                    assert_eq!(
                        store.load(&owner, now + 100_000).err().unwrap().code,
                        ErrorCode::SignalStateCorrupt
                    );
                    assert_eq!(fs::read(&store.path).unwrap(), bytes);
                    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
                }
            }
        }
    }

    #[test]
    fn load_refuses_foreign_descriptor_package_version_and_hash() {
        for (field, value) in [
            ("packageId", "foreign"),
            ("packageVersion", "0.1.3"),
            (
                "packageSha256",
                "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            ),
        ] {
            assert_corrupt_book(|book| {
                book["received"][0]["state"]["descriptor"][field] = json!(value);
            });
        }
    }

    #[test]
    fn load_refuses_uppercase_invite_and_session_ids() {
        for side in ["hosted", "received", "pendingRevocations"] {
            assert_corrupt_book(|book| book[side][0]["inviteId"] = json!("A".repeat(32)));
        }
        assert_corrupt_book(|book| {
            book["received"][0]["state"]["descriptor"]["sessionId"] = json!("A".repeat(32));
        });
    }

    #[test]
    fn load_refuses_duplicate_entries_and_pending_received_overlap() {
        for side in ["hosted", "received", "pendingRevocations"] {
            assert_corrupt_book(|book| {
                let duplicate = book[side][0].clone();
                book[side].as_array_mut().unwrap().push(duplicate);
            });
        }
        assert_corrupt_book(|book| {
            book["pendingRevocations"][0]["inviteId"] = book["received"][0]["inviteId"].clone();
        });
    }

    #[test]
    fn load_refuses_state_field_inconsistency() {
        for state in ["joinable", "joined"] {
            assert_corrupt_book(|book| book["received"][0]["state"] = json!({"state": state}));
        }
        for state in ["pending", "accepted", "declined", "revoked", "expired"] {
            assert_corrupt_book(|book| {
                book["received"][0]["state"]["state"] = json!(state);
            });
        }
        assert_corrupt_book(|book| {
            book["hosted"][0]["state"] = json!({"state": "invited", "descriptor": {}});
        });
    }

    #[test]
    fn load_refuses_invalid_keys_limits_packages_and_pending_deadlines() {
        for (side, field) in [
            ("hosted", "invitee"),
            ("received", "host"),
            ("pendingRevocations", "host"),
        ] {
            assert_corrupt_book(|book| book[side][0][field] = json!("invalid key"));
        }
        for side in ["hosted", "received"] {
            assert_corrupt_book(|book| book[side][0]["packageId"] = json!("bad\n"));
            assert_corrupt_book(|book| book[side][0]["packageVersion"] = json!("x".repeat(8192)));
            assert_corrupt_book(|book| book[side][0]["packageSha256"] = json!("A".repeat(64)));
        }
        assert_corrupt_book(|book| book["received"][0]["note"] = json!("x".repeat(141)));
        assert_corrupt_book(|book| book["received"][0]["state"]["sessionExpiresAt"] = json!(0));
        assert_corrupt_book(|book| {
            book["pendingRevocations"][0]["keepUntil"] = json!(MAX_INVITE_TTL_SECS - 1)
        });
        for side in ["hosted", "received", "pendingRevocations"] {
            assert_corrupt_book(|book| {
                let original = book[side][0].clone();
                book[side] = json!(
                    (0..=INVITE_CAPACITY)
                        .map(|i| {
                            let mut entry = original.clone();
                            entry["inviteId"] = json!(format!("{i:032x}"));
                            entry
                        })
                        .collect::<Vec<_>>()
                );
            });
        }
    }

    #[test]
    fn valid_invite_book_round_trips_and_pending_revocations_expire_on_load() {
        let dir = TempState::new();
        let store = SignalStore::new(&dir.0);
        let owner = Keys::generate().public_key();
        let now = 200_000;
        let mut state = StoredSignal::empty(&owner, now);
        state.invites = valid_book(Keys::generate().public_key(), now);
        for joined in [false, true] {
            if joined {
                state
                    .invites
                    .mark_joined("22222222222222222222222222222222", now)
                    .unwrap();
            }
            store.save(&state).unwrap();
            let before = fs::read(&store.path).unwrap();
            let (loaded, changed) = store.load(&owner, now).unwrap();
            assert!(!changed);
            assert_eq!(loaded.invites, state.invites);
            assert_eq!(fs::read(&store.path).unwrap(), before);
        }
        let (expired, changed) = store.load(&owner, now + 86400).unwrap();
        assert!(changed);
        assert!(expired.invites.pending_revocations.is_empty());
        store.save(&expired).unwrap();
        let (reloaded, _) = store.load(&owner, now + 86400).unwrap();
        assert_eq!(reloaded.invites, expired.invites);
    }

    fn invite(id: u128, sent_at: u64) -> SignalMessage {
        SignalMessage::Invite {
            v: 1,
            id: format!("{id:032x}"),
            sent_at,
            expires_at: sent_at + 86400,
            invite_id: format!("{id:032x}"),
            package_id: "skycraft".into(),
            package_version: "0.1.2".into(),
            package_sha256: None,
            note: None,
        }
    }

    #[test]
    fn load_and_next_save_remove_unexpired_legacy_presence_only() {
        let dir = TempState::new();
        let store = SignalStore::new(&dir.0);
        let owner = Keys::generate().public_key();
        let peer = Keys::generate().public_key();
        let now = 200_000;
        let live = |id| SignalMessage::Presence {
            v: 1,
            id: format!("{id:032x}"),
            sent_at: now,
            expires_at: now + 300,
            state: super::super::PresenceState::Playing,
            package_id: Some("skycraft".into()),
            package_title: Some("SkyCraft".into()),
        };
        let mut state = StoredSignal::empty(&owner, now);
        state.invites = valid_book(peer, now);
        for (sender, id, message) in [
            (peer, 1, live(1)),
            (peer, 2, invite(2, now)),
            (owner, 3, live(3)),
        ] {
            state.replay.push(SavedReplay {
                sender: sender.to_hex(),
                message_id: message.id().into(),
                wrap_id: format!("{id:064x}"),
                expires_at: message.expires_at(),
            });
            if sender == peer {
                state.received.push(StoredMessage {
                    sender: sender.to_hex(),
                    wrap_id: format!("{id:064x}"),
                    message,
                });
            } else {
                state.sent.push(SentRecord {
                    report: SendReport {
                        message_id: message.id().into(),
                        recipient_npub: crate::npub(&peer),
                        accepted_by: vec!["wss://relay.example".into()],
                        rejected_by: vec![],
                        inbox_source: "private".into(),
                    },
                    message,
                });
            }
        }
        // An opaque orphan replay id must keep protecting its message; its type
        // cannot be reconstructed from schema-v1's replay-only fields.
        let orphan = SavedReplay {
            sender: peer.to_hex(),
            message_id: format!("{:032x}", 4),
            wrap_id: format!("{:064x}", 4),
            expires_at: now + 300,
        };
        state.replay.push(orphan);
        state.validate(&owner).unwrap();
        let original = serde_json::to_vec(&state).unwrap();
        fs::write(&store.path, &original).unwrap();
        let (loaded, changed) = store.load(&owner, now).unwrap();
        assert!(changed);
        assert_eq!(fs::read(&store.path).unwrap(), original);
        assert_eq!(loaded.received.len(), 1);
        assert_eq!(loaded.received[0].message, invite(2, now));
        assert!(loaded.sent.is_empty());
        assert_eq!(
            loaded
                .replay
                .iter()
                .map(|e| e.message_id.clone())
                .collect::<Vec<_>>(),
            [format!("{:032x}", 2), format!("{:032x}", 4)]
        );
        assert_eq!(loaded.invites, state.invites);
        loaded.validate(&owner).unwrap();
        store.save(&loaded).unwrap();
        let saved = fs::read(&store.path).unwrap();
        assert!(
            !String::from_utf8(saved.clone())
                .unwrap()
                .contains("presence")
        );
        let (reloaded, changed) = store.load(&owner, now).unwrap();
        assert!(!changed);
        assert_eq!(
            reloaded.replay_entries().unwrap(),
            loaded.replay_entries().unwrap()
        );
        // Save also enforces the privacy boundary for an older in-memory state.
        store.save(&state).unwrap();
        assert_eq!(fs::read(&store.path).unwrap(), saved);
    }

    #[test]
    fn version_one_without_invites_loads_an_empty_book() {
        let owner = Keys::generate().public_key();
        let old = serde_json::json!({
            "version": 1,
            "owner": owner.to_hex(),
            "highWaterNow": 200_000,
            "received": [],
            "sent": [],
            "replay": []
        });
        let state: StoredSignal = serde_json::from_value(old).unwrap();
        state.validate(&owner).unwrap();
        assert_eq!(state.invites, InviteBook::default());
        let saved = serde_json::to_value(&state).unwrap();
        assert_eq!(saved["version"], 1);
        assert_eq!(
            saved["invites"],
            serde_json::json!({"hosted": [], "received": [], "pendingRevocations": []})
        );
    }

    #[test]
    fn history_caps_drop_expired_first_and_keep_all_live_replay_keys() {
        let owner = Keys::generate().public_key();
        let sender = Keys::generate().public_key();
        let now = 200_000;
        let mut state = StoredSignal::empty(&owner, now);
        let mut replay = vec![];
        for id in 0..503u128 {
            let message = invite(
                id,
                if id == 0 {
                    now - 86400
                } else {
                    now - 502 + id as u64
                },
            );
            let wrap_id = EventId::from_hex(&format!("{id:064x}")).unwrap();
            replay.push(ReplayEntry {
                sender,
                message_id: message.id().into(),
                wrap_id,
                expires_at: message.expires_at(),
            });
            state.received.push(StoredMessage {
                sender: sender.to_hex(),
                wrap_id: wrap_id.to_hex(),
                message,
            });
        }
        state.set_replay(replay);
        for id in 0..202u128 {
            let message = invite(
                id,
                if id == 0 {
                    now - 86400
                } else {
                    now - 201 + id as u64
                },
            );
            state.sent.push(SentRecord {
                report: SendReport {
                    message_id: message.id().into(),
                    recipient_npub: crate::npub(&sender),
                    accepted_by: vec!["wss://fixture.example".into()],
                    rejected_by: vec![],
                    inbox_source: "fallback".into(),
                },
                message,
            });
        }
        state.prune(now);
        assert_eq!(state.received.len(), 500);
        assert_eq!(state.received[0].message.id(), format!("{:032x}", 502));
        assert_eq!(state.received[499].message.id(), format!("{:032x}", 3));
        assert_eq!(state.sent.len(), 200);
        assert_eq!(state.sent[0].message.id(), format!("{:032x}", 201));
        assert_eq!(state.sent[199].message.id(), format!("{:032x}", 2));
        assert_eq!(state.replay.len(), 502);
        assert_eq!(state.replay[0].message_id, format!("{:032x}", 1));
        state.validate(&owner).unwrap();
        // Earlier time cannot restore the expired id, even in memory.
        state.prune(now - 100);
        assert_eq!(state.high_water_now, now);
        assert_eq!(state.replay.len(), 502);
    }
}
