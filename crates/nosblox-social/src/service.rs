//! Relay I/O for identity and friends (task T2). Signing happens here with the
//! identity's `Keys`; the nostr-sdk `Client` never holds a signer.
#![allow(unused_variables, dead_code)] // remove when implemented

use crate::snapshot::{SnapshotStore, StoredSocial};
use crate::{
    IdentitySummary, LoadedIdentity, ProfileEdit, PublishReport, RelayEntry, Result, SocialConfig,
    SocialSnapshot, SyncReport,
};
use tokio::sync::Mutex;

pub struct SocialService {
    config: SocialConfig,
    identity: LoadedIdentity,
    store: SnapshotStore,
    /// Also serializes every read-modify-publish operation.
    state: Mutex<StoredSocial>,
    client: nostr_sdk::client::Client,
}

impl SocialService {
    /// Loads the stored state, builds a client, adds the effective relays plus
    /// discovery relays, and starts connecting without waiting.
    pub async fn start(config: SocialConfig, identity: LoadedIdentity) -> Result<Self> {
        todo!("T2")
    }

    pub fn identity(&self) -> IdentitySummary {
        self.identity.summary()
    }

    /// Cached state, no network.
    pub async fn snapshot(&self) -> SocialSnapshot {
        todo!("T2")
    }

    /// Fetches the owner's kinds 0, 3, 10002, then kind 0 for every contact.
    pub async fn sync(&self) -> Result<SyncReport> {
        todo!("T2")
    }

    pub async fn follow(&self, target: &str, petname: Option<String>) -> Result<PublishReport> {
        todo!("T2")
    }

    pub async fn unfollow(&self, target: &str) -> Result<PublishReport> {
        todo!("T2")
    }

    pub async fn update_profile(&self, edit: ProfileEdit) -> Result<PublishReport> {
        todo!("T2")
    }

    pub async fn set_relays(&self, relays: Vec<RelayEntry>) -> Result<PublishReport> {
        todo!("T2")
    }

    pub async fn shutdown(&self) {
        self.client.shutdown().await;
    }
}
