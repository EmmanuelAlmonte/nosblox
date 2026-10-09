//! Signal-only durable state. No social snapshot or social service access.

use super::{InviteBook, REPLAY_CAPACITY, ReplayEntry, SendReport, SignalMessage};
use crate::util::write_atomic;
use crate::{ErrorCode, Result, SocialError, parse_public_key};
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
                || entry.report.accepted_by.len() + entry.report.rejected_by.len() > 8
                || !matches!(
                    entry.report.inbox_source.as_str(),
                    "nip17" | "nip65" | "fallback"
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
        let changed = now > state.high_water_now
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
        let bytes = serde_json::to_vec_pretty(state).map_err(|_| {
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
    use nostr::key::Keys;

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
            serde_json::json!({"hosted": [], "received": []})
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
