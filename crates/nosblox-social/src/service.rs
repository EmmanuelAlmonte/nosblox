//! Relay I/O for identity and friends. The social relay client never holds a signer.

use crate::auth::{
    RelayAuth, SIGN_IN_REFUSED, every_relay_refused, needs_sign_in, send_with_sign_in,
};
use crate::diag::{self, rec};
use crate::relays::{
    mentions_private_relay_beside, validate_relay_entry, validate_relay_list, validate_relay_url,
};
use crate::remote::{self, AuthUrlSink};
use crate::signer::EventSigner;
use crate::snapshot::{
    RelayPrivacy, RelayPrivacyStore, SnapshotStore, StoredSocial, contacts_from_event,
};
use crate::transport::{ConnectionPolicy, PolicyTransport, TransportLimits};
use crate::util::unix_now;
use crate::zap::{ZapFlow, ZapView};
use crate::zap_http::ZapClient;
use crate::zap_request::{
    SignedZapRequest, ZapRequestParts, anonymous_zap_relays, public_zap_relays, public_zap_request,
};
use crate::{
    ErrorCode, IdentitySummary, LoadedIdentity, MAX_ABOUT_CHARS, MAX_CONTACTS, MAX_FOLLOWERS,
    MAX_NAME_CHARS, MAX_PETNAME_CHARS, PROFILE_FETCH_CHUNK, ProfileEdit, PublishReport,
    RelayAuthReport, RelayEntry, RelayFailure, Result, SocialConfig, SocialError, SocialSnapshot,
    SyncReport, parse_public_key,
};
use nosblox_diag::{Level, enabled, key, text};
use nostr::event::{Event, EventBuilder, FinalizeUnsignedEvent, Kind, Tag, UnsignedEvent};
use nostr::filter::Filter;
use nostr::key::PublicKey;
use nostr::message::{RelayMessage, SubscriptionId};
use nostr::types::Timestamp;
use nostr_sdk::client::Client;
use nostr_sdk::relay::{Relay, RelayNotification, RelayStatus};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::future::poll_fn;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::Mutex;
use tokio::task::JoinSet;

pub struct SocialService {
    config: SocialConfig,
    identity: LoadedIdentity,
    store: SnapshotStore,
    privacy_store: RelayPrivacyStore,
    /// Also serializes every read-modify-publish operation.
    state: Mutex<ServiceState>,
    client: nostr_sdk::client::Client,
    policy: ConnectionPolicy,
    /// NIP-42 sign-in (S7.2); holds keys only for a local-key identity.
    auth: RelayAuth,
    signer: Mutex<SigningState>,
    /// Zap tip sessions (`zap.rs`). Its LNURL client is the build's own
    /// (`ZapClient::for_build`: production, or the regtest lab's in a
    /// `zap-lab` build) unless a test passed another to
    /// `start_with_zap_client`.
    pub(crate) zap: ZapFlow,
    /// The client's relay logger (docs/design/diagnostics.md 4.2).
    logger: crate::diag::Logger,
}

struct SigningState {
    signer: Option<EventSigner>,
    confirmed: bool,
}

#[derive(Clone)]
struct ServiceState {
    social: StoredSocial,
    privacy: RelayPrivacy,
}

impl ServiceState {
    fn to_snapshot(&self, config: &SocialConfig) -> SocialSnapshot {
        self.social.to_snapshot(config, &self.privacy)
    }
}

impl SocialService {
    /// Loads the stored state, builds a client, adds the effective relays plus
    /// discovery relays, and starts connecting without waiting.
    pub async fn start(config: SocialConfig, identity: LoadedIdentity) -> Result<Self> {
        Self::start_with(config, identity, None).await
    }

    /// Starts without contacting the signer; approval URLs are surfaced through `auth`.
    pub async fn start_with(
        config: SocialConfig,
        identity: LoadedIdentity,
        auth: Option<Arc<dyn AuthUrlSink>>,
    ) -> Result<Self> {
        Self::start_with_zap_client(config, identity, auth, ZapClient::for_build()).await
    }

    /// Tests only: `start_with` with another LNURL client for zap tips. The
    /// client is an argument and never configuration: no `SocialConfig`
    /// field, environment variable or build profile selects it. Never call
    /// it from production code; `start` and `start_with` always pass
    /// `ZapClient::for_build()`.
    #[doc(hidden)]
    pub async fn start_with_zap_client(
        config: SocialConfig,
        identity: LoadedIdentity,
        auth: Option<Arc<dyn AuthUrlSink>>,
        zap: ZapClient,
    ) -> Result<Self> {
        if !config.data_dir.is_absolute() {
            return Err(SocialError::new(
                ErrorCode::Io,
                "The social data folder must be an absolute path.",
            ));
        }
        let privacy_store = RelayPrivacyStore::new(&config.data_dir);
        // Load consent before even constructing a client or quarantining a cache.
        let privacy = privacy_store.load(config.allow_loopback_ws)?;
        let store = SnapshotStore::new(&config.data_dir);
        let state = ServiceState {
            social: store.load(&identity.public_key())?,
            privacy,
        };
        let policy = ConnectionPolicy::new(config.timeout).labelled("social");
        let client = Client::builder()
            .websocket_transport(PolicyTransport::new(
                policy.clone(),
                TransportLimits::Social,
            ))
            .monitor(crate::diag::monitor())
            .build();
        let logger = crate::diag::Logger::start(&client, "social");
        let signer = match &identity {
            LoadedIdentity::Local(keys) => Some(EventSigner::Local(keys.clone())),
            LoadedIdentity::Remote(remote) => Some(EventSigner::remote(remote, &config, auth)?),
            LoadedIdentity::ReadOnly(_) => None,
        };
        let auth = RelayAuth::new(identity.keys().cloned(), policy.clone(), config.timeout);
        let service = Self {
            zap: ZapFlow::new(zap, &config.data_dir, config.timeout),
            config,
            identity,
            store,
            privacy_store,
            state: Mutex::new(state),
            client,
            policy,
            auth,
            signer: Mutex::new(SigningState {
                signer,
                confirmed: false,
            }),
            logger,
        };
        let startup = service.policy.scope();
        {
            let state = service.state.lock().await;
            if let Err(error) = service.reconcile(&state).await {
                service.policy.shutdown().await;
                service.client.shutdown().await;
                service.logger.finish().await;
                return Err(error);
            }
        }
        startup.commit();
        Ok(service)
    }

    pub fn identity(&self) -> IdentitySummary {
        self.identity.summary()
    }

    /// Cached state, no network.
    pub async fn snapshot(&self) -> SocialSnapshot {
        self.state.lock().await.to_snapshot(&self.config)
    }

    /// S7.2: normalized URLs of the relays the player added (their list in use
    /// and private relays), never default or discovery relays. Only these may
    /// receive NIP-42 AUTH; signaling needs them to tell its own relays apart.
    pub async fn own_relays(&self) -> Vec<String> {
        let state = self.state.lock().await;
        self.own_urls(&state).into_iter().collect()
    }

    /// Bounded per-relay NIP-42 outcomes since start (S7.2). No network.
    pub fn relay_auth(&self) -> Vec<RelayAuthReport> {
        self.policy.auth_report()
    }

    /// Fetches the owner's kinds 0, 3, 10002, then kind 0 for every contact.
    pub async fn sync(&self) -> Result<SyncReport> {
        let started = Instant::now();
        let result = self.sync_inner().await;
        match &result {
            Ok(report) => self.log_friends_sync(report, started).await,
            Err(error) => rec(
                Level::Warn,
                "friends.sync",
                None,
                json!({"code": error.code, "error": text(&error.to_string()), "ms": diag::ms(started)}),
            ),
        }
        result
    }

    /// `friends.sync`: contacts and resolved profiles; at debug also which
    /// contacts follow back (one extra relay read per sync, made only while
    /// diagnostics record debug, as on the development machines).
    async fn log_friends_sync(&self, report: &SyncReport, started: Instant) {
        if !enabled(Level::Info) {
            return;
        }
        let state = self.state.lock().await;
        let contacts: Vec<PublicKey> = state
            .social
            .contacts_event
            .as_ref()
            .map(contacts_from_event)
            .unwrap_or_default()
            .into_iter()
            .map(|(pk, _, _)| pk)
            .collect();
        let resolved = contacts
            .iter()
            .filter(|pk| state.social.profiles.contains_key(&pk.to_hex()))
            .count();
        let read = self.urls(&state, true, false);
        drop(state);
        let owner = self.identity.public_key();
        let checked = enabled(Level::Debug);
        let mut follows_back = BTreeSet::new();
        let mut back_failed = 0;
        let chunks = if checked {
            contacts.chunks(PROFILE_FETCH_CHUNK).collect()
        } else {
            vec![]
        };
        for chunk in chunks {
            let (events, answered, _) = self
                .fetch(
                    read.clone(),
                    Filter::new()
                        .authors(chunk.iter().copied())
                        .kind(Kind::ContactList)
                        .pubkey(owner),
                )
                .await;
            if answered.is_empty() {
                back_failed += 1;
            }
            for event in events {
                if chunk.contains(&event.pubkey)
                    && event.kind == Kind::ContactList
                    && event.verify().is_ok()
                    && contacts_from_event(&event)
                        .iter()
                        .any(|(pk, _, _)| *pk == owner)
                {
                    follows_back.insert(event.pubkey);
                }
            }
        }
        let short = |keys: Vec<&PublicKey>| -> Vec<String> {
            let mut keys: Vec<String> = keys.into_iter().map(|k| key(&k.to_hex())).collect();
            keys.sort();
            keys
        };
        let mutual = short(
            contacts
                .iter()
                .filter(|pk| follows_back.contains(pk))
                .collect(),
        );
        let one_way = short(
            contacts
                .iter()
                .filter(|pk| !follows_back.contains(pk))
                .collect(),
        );
        let (followers, mutual, one_way) = if checked {
            (json!(follows_back.len()), json!(mutual), json!(one_way))
        } else {
            (Value::Null, Value::Null, Value::Null)
        };
        rec(
            Level::Info,
            "friends.sync",
            None,
            json!({
                "key": key(&owner.to_hex()),
                "contacts": contacts.len(), "followers": followers,
                "mutual": mutual, "one_way": one_way,
                "follow_back_checked": checked && back_failed == 0,
                "profiles_resolved": resolved,
                "relays": {
                    "answered": report.answered.iter().map(|u| diag::url(u)).collect::<Vec<_>>(),
                    "failed": report.failed.iter().map(|f| json!({
                        "url": diag::url(&f.url), "error": text(&f.error),
                    })).collect::<Vec<_>>(),
                },
                "ms": diag::ms(started),
            }),
        );
        rec(
            Level::Debug,
            "friends.sync",
            None,
            json!({"contact_keys": short(contacts.iter().collect())}),
        );
    }

    async fn sync_inner(&self) -> Result<SyncReport> {
        let mut state = self.state.lock().await;
        // A cancelled earlier sync can leave uncommitted entries in the SDK
        // pool even though its scope restored admission. Repair before reads.
        self.reconcile(&state).await?;
        let read_set = self.urls(&state, true, false);
        let (events, answered, failed) = self
            .fetch(
                read_set,
                Filter::new().author(self.identity.public_key()).kinds([
                    Kind::Metadata,
                    Kind::ContactList,
                    Kind::RelayList,
                ]),
            )
            .await;
        if answered.is_empty() {
            return Err(every_relay_refused(failed.iter().map(|f| f.error.as_str()))
                .unwrap_or_else(|| unreachable(ErrorCode::RelayUnreachable)));
        }
        let mut next = state.clone();
        // Contacts must be offered before their profiles.
        for event in &events {
            next.social.offer(event);
        }
        // Profiles are read from the relays the fetched list selects, so the pool
        // changes before the save; a failed save restores the pool and policy (S7.1a).
        let previous_pool = self.pool_urls().await?;
        let policy_change = self.policy.scope();
        let result = async {
            self.reconcile(&next).await?;
            let read_set = self.urls(&next, true, false);
            self.fetch_followers(&mut next, read_set.clone()).await;
            self.fetch_profiles(&mut next, read_set).await;
            next.social.prune_profiles();
            next.social.synced_at = Some(unix_now());
            self.commit(&mut state, next).await
        }
        .await;
        if result.is_err() {
            self.restore_pool(&previous_pool).await?;
        }
        result?;
        policy_change.commit();
        Ok(SyncReport {
            snapshot: state.to_snapshot(&self.config),
            answered,
            failed,
        })
    }

    pub async fn follow(&self, target: &str, petname: Option<String>) -> Result<PublishReport> {
        let result = self.edit_follows(target, petname, true).await;
        log_follow("friends.follow", target, &result);
        result
    }

    pub async fn unfollow(&self, target: &str) -> Result<PublishReport> {
        let result = self.edit_follows(target, None, false).await;
        log_follow("friends.unfollow", target, &result);
        result
    }

    pub async fn update_profile(&self, edit: ProfileEdit) -> Result<PublishReport> {
        self.require_signer()?;
        for (value, limit, newline) in [
            (&edit.name, MAX_NAME_CHARS, false),
            (&edit.display_name, MAX_NAME_CHARS, false),
            (&edit.about, MAX_ABOUT_CHARS, true),
        ] {
            if value.as_ref().is_some_and(|s| {
                s.chars().count() > limit
                    || s.chars().any(|c| c.is_control() && !(newline && c == '\n'))
            }) {
                return Err(SocialError::new(
                    ErrorCode::ProfileInvalid,
                    "Profile text is too long or contains unsupported control characters.",
                ));
            }
        }
        let mut state = self.state.lock().await;
        let mut next = self.base(&state, Kind::Metadata, false).await?;
        let base = next.social.metadata_event.as_ref();
        let mut object = base
            .and_then(|e| serde_json::from_str::<serde_json::Value>(&e.content).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        for (key, value) in [
            ("name", edit.name),
            ("display_name", edit.display_name),
            ("about", edit.about),
        ] {
            if let Some(value) = value {
                if key == "display_name" {
                    object.remove("displayName");
                }
                let value = value.trim();
                if value.is_empty() {
                    object.remove(key);
                } else {
                    object.insert(key.into(), value.into());
                }
            }
        }
        let event = self
            .sign(build_event(
                self.identity.public_key(),
                Kind::Metadata,
                serde_json::Value::Object(object).to_string(),
                base.map(|e| e.tags.iter().cloned().collect())
                    .unwrap_or_default(),
                base,
            ))
            .await?;
        let (accepted_by, rejected_by) = self
            .publish(
                &event,
                self.urls(&state, false, true),
                &state.privacy.private_relays,
            )
            .await?;
        next.social.offer(&event);
        self.commit(&mut state, next).await?;
        Ok(PublishReport {
            snapshot: state.to_snapshot(&self.config),
            accepted_by,
            rejected_by,
        })
    }

    pub async fn set_relays(&self, relays: Vec<RelayEntry>) -> Result<PublishReport> {
        let relays = validate_relay_list(&relays, self.config.allow_loopback_ws)?;
        let (private_relays, public_relays): (Vec<_>, Vec<_>) =
            relays.iter().cloned().partition(|relay| relay.private);
        if !public_relays.is_empty() {
            // Private read/write flags cannot make an incomplete publication valid.
            validate_relay_list(&public_relays, self.config.allow_loopback_ws)?;
        }
        let mut state = self.state.lock().await;
        // A tip in progress was reviewed against the relays as they were. It
        // ends before they change, and so do its receipt watches: a relay
        // that is about to become private is not named or watched after this.
        self.zap.end_session().await;
        let previous_pool = self.pool_urls().await?;
        let policy_change = self.policy.scope();
        let mut next = state.clone();
        next.privacy = RelayPrivacy {
            version: 1,
            private_only: public_relays.is_empty(),
            private_relays,
        };
        let result = async {
            let (accepted_by, rejected_by) = if self.identity.can_sign()
                && !public_relays.is_empty()
            {
                // Refuse a known leak before adding or contacting submitted URLs.
                let public_urls: Vec<&str> = public_relays.iter().map(|r| r.url.as_str()).collect();
                if let Some(base) = &next.social.relay_list_event
                    && mentions_private_relay_beside(
                        &base.content,
                        &next.privacy.private_relays,
                        &public_urls,
                    )
                {
                    return Err(private_relay_mention());
                }
                // An explicit public save may contact its submitted relays to leave
                // the mode. Old URLs remain gated until the save succeeds.
                let new_urls: BTreeSet<String> = relays.iter().map(|r| r.url.clone()).collect();
                // The player is adding these relays now, so they are theirs during
                // this save too (`next` still holds the old list; S8.1 wave 2). The
                // scope restores the committed answerable set if the save fails (S7.2).
                let mut answerable = self.answerable_urls(&next);
                if self.auth.can_answer() {
                    answerable.extend(new_urls.iter().cloned());
                }
                // One of them may be connected already in another role (a default
                // or discovery relay): that connection is closed and the relay is
                // dropped here, so add_urls opens a new one (S7.2a rule 5).
                for url in self.policy.extend_answerable(answerable) {
                    if let Ok(Some(relay)) = self.client.relay(url.as_str()).await {
                        self.client
                            .remove_relay(relay.url())
                            .await
                            .map_err(|_| internal())?;
                    }
                }
                self.add_urls(&new_urls).await?;
                let mut read_urls = self.urls(&state, true, false);
                read_urls.extend(relays.iter().filter(|r| r.read).map(|r| r.url.clone()));
                let (events, _, _) = self
                    .fetch(
                        read_urls,
                        Filter::new()
                            .author(self.identity.public_key())
                            .kind(Kind::RelayList),
                    )
                    .await;
                for event in events {
                    next.social.offer(&event);
                }
                let content = next
                    .social
                    .relay_list_event
                    .as_ref()
                    .map(|e| e.content.clone())
                    .unwrap_or_default();
                let tags = relay_list_tags(&public_relays)?;
                let event = self
                    .sign(build_event(
                        self.identity.public_key(),
                        Kind::RelayList,
                        content,
                        tags,
                        next.social.relay_list_event.as_ref(),
                    ))
                    .await?;
                let mut urls = self.urls(&state, false, true);
                urls.extend(relays.iter().filter(|r| r.write).map(|r| r.url.clone()));
                // New relays must be in the pool before explicit publication.
                self.add_urls(&urls).await?;
                let result = self
                    .publish(&event, urls, &next.privacy.private_relays)
                    .await?;
                next.social.offer(&event);
                result
            } else {
                (vec![], vec![])
            };
            next.social.local_relays = Some(public_relays);
            self.reconcile(&next).await?;
            self.store.save_relays(
                &next.social,
                &self.privacy_store,
                &state.privacy,
                &next.privacy,
            )?;
            Ok::<_, SocialError>((accepted_by, rejected_by))
        }
        .await;
        // Restore the actual previous pool on *every* error, including failed
        // entry into private-only mode and partial add/reconcile failures.
        if result.is_err() {
            self.restore_pool(&previous_pool).await?;
        }
        let (accepted_by, rejected_by) = result?;
        *state = next;
        policy_change.commit();
        Ok(PublishReport {
            snapshot: state.to_snapshot(&self.config),
            accepted_by,
            rejected_by,
        })
    }

    pub async fn shutdown(&self) {
        // Ends any tip session and its receipt watches; no new one opens.
        self.zap.shutdown().await;
        let _state = self.state.lock().await;
        self.policy.shutdown().await;
        self.client.shutdown().await;
        if let Some(signer) = self.signer.lock().await.signer.take() {
            signer.shutdown().await;
        }
        self.logger.finish().await;
    }

    fn require_signer(&self) -> Result<()> {
        if !self.identity.can_sign() {
            return Err(SocialError::new(
                ErrorCode::IdentityReadOnly,
                "This identity can only read. Import its secret key to make changes.",
            ));
        }
        Ok(())
    }

    async fn sign(&self, unsigned: UnsignedEvent) -> Result<Event> {
        let mut signing = self.signer.lock().await;
        let signer = signing.signer.as_ref().ok_or_else(internal)?;
        let owner = self.identity.public_key();
        if !signing.confirmed {
            signer.confirm_user(owner).await?;
            signing.confirmed = true;
        }
        let signer = signing.signer.as_ref().ok_or_else(internal)?;
        tokio::time::timeout(self.config.signer_timeout, signer.sign(owner, unsigned))
            .await
            .map_err(|_| remote::unreachable())?
    }

    // ---- Zap tips: what `zap.rs` may ask of the service ----------------------

    /// The identity a tip session is bound to.
    pub(crate) fn zap_owner(&self) -> PublicKey {
        self.identity.public_key()
    }

    /// Copies what one tip step needs from the saved state, under the state
    /// lock, and releases it. No network. The two `relays` lists are computed
    /// here, at the moment of the call, by `zap_request`: never from the URL
    /// helper below, so a private relay or a discovery relay is never named.
    pub(crate) async fn zap_view(&self, recipients: &[PublicKey]) -> ZapView {
        let state = self.state.lock().await;
        let contacts: BTreeSet<PublicKey> = if recipients.is_empty() {
            BTreeSet::new()
        } else {
            state
                .social
                .contacts_event
                .as_ref()
                .map(contacts_from_event)
                .unwrap_or_default()
                .into_iter()
                .map(|(key, _, _)| key)
                .collect()
        };
        ZapView {
            can_sign: self.identity.can_sign(),
            read_urls: self.urls(&state, true, false),
            public_relays: public_zap_relays(&state.social, &self.config, &state.privacy),
            anonymous_relays: anonymous_zap_relays(&self.config, &state.privacy),
            followed: recipients
                .iter()
                .map(|key| contacts.contains(key))
                .collect(),
            floors: recipients
                .iter()
                .map(|key| {
                    state
                        .social
                        .profiles
                        .get(&key.to_hex())
                        .map(|profile| profile.created_at)
                })
                .collect(),
        }
    }

    /// Kind 0 events of `recipients` from the relays in `urls` that completed
    /// the request. Read on demand for a tip; nothing is stored, and the
    /// profile cache is not written. The state lock is not held.
    pub(crate) async fn zap_profiles(
        &self,
        urls: BTreeSet<String>,
        recipients: &[PublicKey],
    ) -> Vec<Event> {
        let (events, _, _) = self
            .fetch(
                urls,
                Filter::new()
                    .authors(recipients.iter().copied())
                    .kind(Kind::Metadata),
            )
            .await;
        events
    }

    /// The only signing entry for tips, and one typed operation: a kind 9734
    /// zap request that `zap_request` builds from `parts` (the session's
    /// recipient and reviewed amount). It takes no event, kind or tag from
    /// its caller. Signed through the identity's signer, so a local key and a
    /// NIP-46 remote signer both work and the returned event is checked
    /// against the request; a read-only identity is refused. The state lock
    /// is not held while the signer is awaited.
    pub(crate) async fn sign_zap_request(
        &self,
        parts: &ZapRequestParts<'_>,
    ) -> Result<SignedZapRequest> {
        self.require_signer()?;
        public_zap_request(parts, self.identity.public_key(), |unsigned| {
            self.sign(unsigned)
        })
        .await
    }

    fn urls(&self, state: &ServiceState, read: bool, write: bool) -> BTreeSet<String> {
        state
            .social
            .effective_relays(&self.config, &state.privacy)
            .into_iter()
            .filter(|r| (read && r.read) || (write && r.write))
            .map(|r| {
                validate_relay_entry(&r, self.config.allow_loopback_ws)
                    .expect("effective relay entries are validated")
            })
            .chain(
                self.config
                    .discovery_relays
                    .iter()
                    .filter(|_| !state.privacy.private_only)
                    .filter_map(|url| validate_relay_url(url, self.config.allow_loopback_ws).ok()),
            )
            .collect()
    }

    fn own_urls(&self, state: &ServiceState) -> BTreeSet<String> {
        state
            .social
            .own_relays(&self.config, &state.privacy)
            .iter()
            .filter_map(|r| validate_relay_entry(r, self.config.allow_loopback_ws).ok())
            .collect()
    }

    /// Remote-signer and watch-only identities never answer AUTH (S7.2).
    fn answerable_urls(&self, state: &ServiceState) -> BTreeSet<String> {
        if self.auth.can_answer() {
            self.own_urls(state)
        } else {
            BTreeSet::new()
        }
    }

    async fn add_urls(&self, urls: &BTreeSet<String>) -> Result<()> {
        // Only receives normalized URLs from validated entries (set_relays), or
        // the validated effective/discovery entries checked by reconcile.
        self.policy.extend_allowed(urls);
        for url in urls {
            if self
                .client
                .add_relay(url.as_str())
                .connect_timeout(crate::transport::connect_timeout(self.config.timeout))
                .retry_interval(crate::transport::RECONNECT_RETRY)
                .adjust_retry_interval(false)
                .await
                .map_err(|_| internal())?
            {
                rec(
                    Level::Debug,
                    "relay.add",
                    None,
                    json!({"url": diag::url(url), "client": "social"}),
                );
            }
        }
        self.client.connect().await;
        Ok(())
    }

    async fn reconcile(&self, state: &ServiceState) -> Result<()> {
        for relay in state.social.effective_relays(&self.config, &state.privacy) {
            validate_relay_entry(&relay, self.config.allow_loopback_ws)?;
        }
        let urls = self.urls(state, true, true);
        self.policy.set_allowed(&urls).await;
        // A relay that stopped being the player's had its signed-in connection
        // closed, and one that became the player's lost the connections of its
        // other role (S7.2a rule 5); drop both from the pool so add_urls
        // reconnects them at once.
        for url in self.policy.set_answerable(self.answerable_urls(state)) {
            if let Ok(Some(relay)) = self.client.relay(url.as_str()).await {
                self.client
                    .remove_relay(relay.url())
                    .await
                    .map_err(|_| internal())?;
            }
        }
        if state.privacy.private_only {
            // add_urls connects the pool: remove public relays before that can
            // reconnect an old default, discovery or published-list relay.
            self.remove_other_relays(&urls).await?;
        }
        self.add_urls(&urls).await?;
        if !state.privacy.private_only {
            self.remove_other_relays(&urls).await?;
        }
        Ok(())
    }

    /// Normalized pool membership, including connection attempts without REQ/EVENT.
    #[doc(hidden)]
    pub async fn pool_urls(&self) -> Result<BTreeSet<String>> {
        self.client
            .relays()
            .await
            .keys()
            .map(|url| {
                let parsed = nostr::types::url::Url::parse(url.as_str()).map_err(|_| internal())?;
                let mut normalized = parsed.to_string();
                if parsed.path() == "/" {
                    normalized.pop();
                }
                Ok(normalized)
            })
            .collect()
    }

    async fn restore_pool(&self, urls: &BTreeSet<String>) -> Result<()> {
        // Remove uncommitted entries before connect() can reconnect the pool.
        self.remove_other_relays(urls).await?;
        self.add_urls(urls).await
    }

    async fn remove_other_relays(&self, urls: &BTreeSet<String>) -> Result<()> {
        self.policy.set_allowed(urls).await;
        for url in self.client.relays().await.keys() {
            // Pool URLs are already admitted; normalization here is only for removal.
            let parsed = nostr::types::url::Url::parse(url.as_str()).map_err(|_| internal())?;
            let mut normalized = parsed.to_string();
            if parsed.path() == "/" {
                normalized.pop();
            }
            if !urls.contains(&normalized) {
                self.client
                    .remove_relay(url)
                    .await
                    .map_err(|_| internal())?;
                rec(
                    Level::Debug,
                    "relay.remove",
                    None,
                    json!({"url": diag::url(url.as_str()), "client": "social"}),
                );
            }
        }
        Ok(())
    }

    async fn fetch(
        &self,
        urls: BTreeSet<String>,
        filter: Filter,
    ) -> (Vec<Event>, Vec<String>, Vec<RelayFailure>) {
        let fetch_started = Instant::now();
        let purpose = self.fetch_purpose(&filter);
        let mut timings = HashMap::new();
        let mut tasks = JoinSet::new();
        let mut pending = HashMap::new();
        for url in urls {
            let client = self.client.clone();
            let filter = filter.clone();
            let timeout = self.config.timeout;
            let reported_url = url.clone();
            let auth = self.auth.clone();
            let handle = tasks.spawn(async move {
                let relay_started = Instant::now();
                // Client::fetch_events hides stream errors; use each explicit relay instead.
                let result = tokio::time::timeout(timeout, async {
                    let relay = client
                        .relay(url.as_str())
                        .await
                        .map_err(|e| e.to_string())?
                        .ok_or_else(|| "The relay is unavailable.".to_string())?;
                    relay
                        .try_connect()
                        .timeout(timeout)
                        .await
                        .map_err(|e| e.to_string())?;
                    let mut events = BTreeSet::new();
                    // At most one sign-in per request (S7.2), then one retry.
                    let mut signed_in = false;
                    loop {
                        match fetch_once(&relay, filter.clone(), &mut events).await {
                            Ok(()) => return Ok(events),
                            Err(None) if !signed_in => {
                                signed_in = true;
                                auth.sign_in(&relay).await.map_err(String::from)?;
                            }
                            Err(None) => return Err(SIGN_IN_REFUSED.into()),
                            Err(Some(error)) => return Err(error),
                        }
                    }
                })
                .await;
                let events = match &result {
                    Ok(Ok(events)) => Some(events.len()),
                    _ => None,
                };
                (url, result, (diag::ms(relay_started), events))
            });
            pending.insert(handle.id(), reported_url);
        }
        let mut events = Vec::new();
        let mut answered = Vec::new();
        let mut failed = Vec::new();
        while let Some(result) = tasks.join_next_with_id().await {
            if let Ok((id, (url, result, timing))) = result {
                pending.remove(&id);
                timings.insert(url.clone(), timing);
                match result {
                    Ok(Ok(got)) => {
                        crate::busy::note_answered(&url);
                        events.extend(got);
                        answered.push(url);
                    }
                    Ok(Err(error)) if crate::busy::is_rate_limited(&error) => {
                        crate::busy::note_rate_limited(&url);
                        failed.push(RelayFailure {
                            url,
                            error: crate::busy::RATE_LIMITED.into(),
                        });
                    }
                    Ok(Err(error)) => failed.push(RelayFailure { url, error }),
                    Err(_) => failed.push(RelayFailure {
                        url,
                        error: "The relay did not answer in time.".into(),
                    }),
                }
            } else if let Err(error) = result
                && let Some(url) = pending.remove(&error.id())
            {
                failed.push(RelayFailure {
                    url,
                    error: "The relay request stopped unexpectedly.".into(),
                });
            }
        }
        answered.sort();
        failed.sort_by(|a, b| a.url.cmp(&b.url));
        let relays: Vec<_> = answered
            .iter()
            .map(|url| (url, None))
            .chain(failed.iter().map(|f| (&f.url, Some(text(&f.error)))))
            .map(|(url, error)| {
                let (ms, events) = timings.get(url).copied().unwrap_or((0, None));
                json!({
                    "url": diag::url(url), "answered": error.is_none(), "events": events,
                    "error": error, "ms": ms,
                })
            })
            .collect();
        rec(
            if answered.is_empty() {
                Level::Warn
            } else {
                Level::Info
            },
            "relay.fetch",
            None,
            json!({
                "purpose": purpose, "client": "social", "relays": relays,
                "events": events.len(), "truncated": false, "ms": diag::ms(fetch_started),
            }),
        );
        (events, answered, failed)
    }

    /// What a social read asks for: `own:<kinds>` for the owner's events,
    /// else `others:<kinds>` (contacts' profiles, a follow target, …).
    fn fetch_purpose(&self, filter: &Filter) -> String {
        let owner = self.identity.public_key();
        let own = filter
            .authors
            .as_ref()
            .is_some_and(|authors| authors.len() == 1 && authors.contains(&owner));
        let kinds: Vec<&str> = filter
            .kinds
            .iter()
            .flatten()
            .map(|kind| diag::kind_name(*kind))
            .collect();
        format!("{}:{}", if own { "own" } else { "others" }, kinds.join("+"))
    }

    async fn base(&self, state: &ServiceState, kind: Kind, follows: bool) -> Result<ServiceState> {
        let (events, answered, failed) = self
            .fetch(
                self.urls(state, true, follows),
                Filter::new().author(self.identity.public_key()).kind(kind),
            )
            .await;
        if answered.is_empty() {
            // A relay that refuses this account is said as such; otherwise the
            // follow-list or unreachable error stays as it was.
            return Err(every_relay_refused(failed.iter().map(|f| f.error.as_str()))
                .filter(|error| {
                    error.code == ErrorCode::RelayRestricted
                        || (error.code == ErrorCode::RelayRateLimited && !follows)
                })
                .unwrap_or_else(|| {
                    unreachable(if follows {
                        ErrorCode::FollowsUnknown
                    } else {
                        ErrorCode::RelayUnreachable
                    })
                }));
        }
        let mut next = state.clone();
        let mut rejected = Vec::new();
        for event in &events {
            if !next.social.offer(event)
                && event.kind == kind
                && event.pubkey == self.identity.public_key()
                && event.verify().is_ok()
            {
                rejected.push(event);
            }
        }
        let base = if follows {
            next.social.contacts_event.as_ref()
        } else {
            next.social.metadata_event.as_ref()
        };
        if (base.is_none() && !failed.is_empty())
            || rejected
                .iter()
                .any(|event| base.is_none_or(|base| event.created_at > base.created_at))
        {
            return Err(SocialError::new(
                if follows {
                    ErrorCode::FollowsUnknown
                } else {
                    ErrorCode::RelayUnreachable
                },
                "The current information could not be read safely. Your saved information has not changed.",
            ));
        }
        Ok(next)
    }

    async fn publish(
        &self,
        event: &Event,
        urls: BTreeSet<String>,
        private: &[RelayEntry],
    ) -> Result<(Vec<String>, Vec<RelayFailure>)> {
        // One gate for every owner publication, before any task can send EVENT.
        validate_owner_publication(event, &urls, private)?;
        let publish_started = Instant::now();
        let mut tasks = JoinSet::new();
        let mut pending = HashMap::new();
        for url in urls {
            let client = self.client.clone();
            let event = event.clone();
            let timeout = self.config.timeout;
            let reported_url = url.clone();
            let auth = self.auth.clone();
            let handle = tasks.spawn(async move {
                let result = tokio::time::timeout(timeout, async {
                    let relay = client
                        .relay(url.as_str())
                        .await
                        .map_err(|e| e.to_string())?
                        .ok_or_else(|| "The relay is unavailable.".to_string())?;
                    relay
                        .try_connect()
                        .timeout(timeout)
                        .await
                        .map_err(|e| e.to_string())?;
                    send_with_sign_in(&client, &relay, &auth, &event, &url, timeout).await
                })
                .await;
                (url, result)
            });
            pending.insert(handle.id(), reported_url);
        }
        let mut accepted = Vec::new();
        let mut rejected = Vec::new();
        while let Some(result) = tasks.join_next_with_id().await {
            if let Ok((id, (url, result))) = result {
                pending.remove(&id);
                match result {
                    Ok(Ok(output)) => {
                        accepted.extend(output.success.keys().map(|u| {
                            validate_relay_url(u.as_str(), self.config.allow_loopback_ws)
                                .unwrap_or_else(|_| u.to_string())
                        }));
                        rejected.extend(output.failed.into_iter().map(|(u, error)| {
                            RelayFailure {
                                url: validate_relay_url(u.as_str(), self.config.allow_loopback_ws)
                                    .unwrap_or_else(|_| u.to_string()),
                                error,
                            }
                        }));
                    }
                    Ok(Err(error)) => rejected.push(RelayFailure { url, error }),
                    Err(_) => rejected.push(RelayFailure {
                        url,
                        error: "The relay could not accept the update in time.".into(),
                    }),
                }
            } else if let Err(error) = result
                && let Some(url) = pending.remove(&error.id())
            {
                rejected.push(RelayFailure {
                    url,
                    error: "The relay request stopped unexpectedly.".into(),
                });
            }
        }
        rec(
            if accepted.is_empty() {
                Level::Warn
            } else {
                Level::Info
            },
            "relay.publish",
            None,
            json!({
                "purpose": diag::kind_name(event.kind), "client": "social",
                "event": diag::short(&event.id.to_hex()), "kind": event.kind.as_u16(),
                "accepted_by": accepted.iter().map(|u| diag::url(u)).collect::<Vec<_>>(),
                "rejected_by": rejected.iter().map(|f| json!({
                    "url": diag::url(&f.url), "error": text(&f.error),
                })).collect::<Vec<_>>(),
                "ms": diag::ms(publish_started),
            }),
        );
        if accepted.is_empty() {
            return Err(
                every_relay_refused(rejected.iter().map(|f| f.error.as_str())).unwrap_or_else(
                    || {
                        SocialError::new(
                            ErrorCode::PublishFailed,
                            "No relay accepted the update. Your saved information has not changed.",
                        )
                    },
                ),
            );
        }
        accepted.sort();
        rejected.sort_by(|a, b| a.url.cmp(&b.url));
        Ok((accepted, rejected))
    }

    async fn commit(&self, state: &mut ServiceState, next: ServiceState) -> Result<()> {
        let previous_pool = self.pool_urls().await?;
        let policy_change = self.policy.scope();
        let result = async {
            self.reconcile(&next).await?;
            self.store.save(&next.social)
        }
        .await;
        if result.is_err() {
            self.restore_pool(&previous_pool).await?;
        }
        result?;
        *state = next;
        policy_change.commit();
        Ok(())
    }

    /// Friends are mutual follows: the follow lists that name the owner. Kept as
    /// before when no relay answers, so a failed request never drops a friend.
    async fn fetch_followers(&self, state: &mut ServiceState, urls: BTreeSet<String>) {
        let (events, answered, _) = self
            .fetch(
                urls,
                Filter::new()
                    .pubkey(self.identity.public_key())
                    .kind(Kind::ContactList)
                    .limit(MAX_FOLLOWERS),
            )
            .await;
        if !answered.is_empty() {
            state.social.set_followers(&events);
        }
    }

    async fn fetch_profiles(&self, state: &mut ServiceState, urls: BTreeSet<String>) {
        let contacts = state
            .social
            .contacts_event
            .as_ref()
            .map(contacts_from_event)
            .unwrap_or_default();
        let mut authors: Vec<_> = contacts.into_iter().map(|(pk, _, _)| pk).collect();
        for follower in state.social.followers.keys() {
            if let Ok(pk) = PublicKey::from_hex(follower)
                && !authors.contains(&pk)
            {
                authors.push(pk);
            }
        }
        for chunk in authors.chunks(PROFILE_FETCH_CHUNK) {
            let (events, _, _) = self
                .fetch(
                    urls.clone(),
                    Filter::new()
                        .authors(chunk.iter().copied())
                        .kind(Kind::Metadata),
                )
                .await;
            for event in events {
                state.social.offer(&event);
            }
        }
    }

    async fn edit_follows(
        &self,
        target: &str,
        petname: Option<String>,
        follow: bool,
    ) -> Result<PublishReport> {
        self.require_signer()?;
        let target = parse_public_key(target)?;
        if follow && target == self.identity.public_key() {
            return Err(SocialError::new(
                ErrorCode::SelfFollow,
                "You cannot follow your own identity.",
            ));
        }
        let mut state = self.state.lock().await;
        let mut next = self.base(&state, Kind::ContactList, true).await?;
        let base = next.social.contacts_event.as_ref();
        let contacts = base.map(contacts_from_event).unwrap_or_default();
        let following = base.is_some_and(|e| e.tags.iter().any(|tag| is_contact_tag(tag, target)));
        if following == follow {
            self.commit(&mut state, next).await?;
            return Ok(PublishReport {
                snapshot: state.to_snapshot(&self.config),
                accepted_by: vec![],
                rejected_by: vec![],
            });
        }
        if follow && contacts.len() >= MAX_CONTACTS {
            return Err(SocialError::new(
                ErrorCode::TooManyFollows,
                "Your follow list has reached its limit.",
            ));
        }
        let mut tags: Vec<_> = base
            .map(|e| e.tags.iter().cloned().collect())
            .unwrap_or_default();
        if follow {
            let mut values = vec!["p".into(), target.to_hex()];
            if let Some(petname) = petname {
                values.extend([
                    String::new(),
                    petname.chars().take(MAX_PETNAME_CHARS).collect(),
                ]);
            }
            tags.push(Tag::parse(values).map_err(|_| internal())?);
        } else {
            tags.retain(|tag| !is_contact_tag(tag, target));
        }
        let event = self
            .sign(build_event(
                self.identity.public_key(),
                Kind::ContactList,
                base.map(|e| e.content.clone()).unwrap_or_default(),
                tags,
                base,
            ))
            .await?;
        let (accepted_by, rejected_by) = self
            .publish(
                &event,
                self.urls(&state, false, true),
                &state.privacy.private_relays,
            )
            .await?;
        next.social.offer(&event);
        if follow {
            let (events, _, _) = self
                .fetch(
                    self.urls(&next, true, false),
                    Filter::new().author(target).kind(Kind::Metadata),
                )
                .await;
            for event in events {
                next.social.offer(&event);
            }
        }
        self.commit(&mut state, next).await?;
        Ok(PublishReport {
            snapshot: state.to_snapshot(&self.config),
            accepted_by,
            rejected_by,
        })
    }
}

/// One request to one relay. `Err(None)`: the relay requires sign-in (S7.2).
async fn fetch_once(
    relay: &Relay,
    filter: Filter,
    events: &mut BTreeSet<Event>,
) -> std::result::Result<(), Option<String>> {
    // SDK streams can end silently on timeout or disconnect. Require a
    // completion for this request, with only the outer deadline in force.
    let id = SubscriptionId::generate();
    let mut notifications = relay.notifications();
    let mut stream = relay
        .stream_events(filter)
        .with_id(id.clone())
        .await
        .map_err(|e| Some(e.to_string()))?;
    while let Some(event) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
        // Without an SDK authenticator, CLOSED auth-required ends the stream
        // with that reason as its error.
        let event = event.map_err(|e| {
            let text = e.to_string();
            (!needs_sign_in(&text)).then_some(text)
        })?;
        events.insert(event);
        // Preserve nostr-sdk 0.45's fetch_events buffer limit.
        if events.len() > 10_000 {
            return Err(Some("The relay sent too many events.".to_string()));
        }
    }
    while let Some(notification) = poll_fn(|cx| notifications.as_mut().poll_next(cx)).await {
        match notification {
            RelayNotification::Message { message } => match message.as_ref() {
                RelayMessage::EndOfStoredEvents(subscription_id)
                    if subscription_id.as_ref() == &id =>
                {
                    return Ok(());
                }
                RelayMessage::Closed {
                    subscription_id,
                    message,
                } if subscription_id.as_ref() == &id => {
                    // CLOSED before EOSE is never a complete answer.
                    return Err(if needs_sign_in(message) {
                        None
                    } else if message.is_empty() {
                        Some("The relay closed the request.".to_string())
                    } else {
                        Some(message.to_string())
                    });
                }
                _ => {}
            },
            RelayNotification::RelayStatus {
                status:
                    RelayStatus::Disconnected
                    | RelayStatus::Terminated
                    | RelayStatus::Banned
                    | RelayStatus::Sleeping
                    | RelayStatus::Shutdown,
            } => {
                break;
            }
            _ => {}
        }
    }
    Err(Some("The relay disconnected before answering.".to_string()))
}

/// `friends.follow` / `friends.unfollow`.
fn log_follow(event: &str, target: &str, result: &Result<PublishReport>) {
    let target = parse_public_key(target)
        .map(|pk| key(&pk.to_hex()))
        .unwrap_or_else(|_| "invalid".into());
    match result {
        Ok(report) => rec(
            Level::Info,
            event,
            None,
            json!({
                "key": target,
                "changed": !report.accepted_by.is_empty(),
                "published": report.accepted_by.iter().map(|u| diag::url(u)).collect::<Vec<_>>(),
                "rejected": report.rejected_by.iter().map(|f| json!({
                    "url": diag::url(&f.url), "error": text(&f.error),
                })).collect::<Vec<_>>(),
            }),
        ),
        Err(error) => rec(
            Level::Warn,
            event,
            None,
            json!({"key": target, "code": error.code, "error": text(&error.to_string())}),
        ),
    }
}

fn validate_owner_publication(
    event: &Event,
    urls: &BTreeSet<String>,
    private: &[RelayEntry],
) -> Result<()> {
    if !matches!(
        event.kind,
        Kind::Metadata | Kind::ContactList | Kind::RelayList
    ) || private.is_empty()
        || urls
            .iter()
            .all(|url| private.iter().any(|relay| &relay.url == url))
    {
        return Ok(());
    }
    let public_urls: Vec<&str> = urls
        .iter()
        .filter(|url| !private.iter().any(|relay| &relay.url == *url))
        .map(String::as_str)
        .collect();
    if mentions_private_relay_beside(&event.content, private, &public_urls)
        || event.tags.iter().any(|tag| {
            tag.as_slice()
                .iter()
                .any(|value| mentions_private_relay_beside(value, private, &public_urls))
        })
    {
        return Err(private_relay_mention());
    }
    Ok(())
}

fn private_relay_mention() -> SocialError {
    SocialError::new(
        ErrorCode::PrivateRelayMentioned,
        "This would publish text that mentions one of your private relays, so nothing was sent. Remove that text with another Nostr app, or mark the relay public.",
    )
}

fn is_contact_tag(tag: &Tag, target: PublicKey) -> bool {
    let values = tag.as_slice();
    values.first().map(String::as_str) == Some("p")
        && values.get(1).and_then(|v| PublicKey::from_hex(v).ok()) == Some(target)
}

fn relay_list_tags(relays: &[RelayEntry]) -> Result<Vec<Tag>> {
    relays
        .iter()
        .filter(|relay| !relay.private)
        .map(|relay| {
            let mut values = vec!["r".to_string(), relay.url.clone()];
            if !relay.read {
                values.push("write".into());
            } else if !relay.write {
                values.push("read".into());
            }
            Tag::parse(values).map_err(|_| internal())
        })
        .collect()
}

fn build_event(
    owner: PublicKey,
    kind: Kind,
    content: String,
    tags: Vec<Tag>,
    base: Option<&Event>,
) -> UnsignedEvent {
    let timestamp = unix_now().max(
        base.map(|e| e.created_at.as_secs().saturating_add(1))
            .unwrap_or(0),
    );
    EventBuilder::new(kind, content)
        .tags(tags)
        .custom_created_at(Timestamp::from_secs(timestamp))
        .finalize_unsigned(owner)
}

fn unreachable(code: ErrorCode) -> SocialError {
    SocialError::new(
        code,
        "No relay answered. Connect to a relay before changing your information.",
    )
}

fn internal() -> SocialError {
    SocialError::new(
        ErrorCode::Internal,
        "The social update could not be prepared.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use nostr::event::FinalizeEvent;
    use nostr::key::Keys;
    use std::time::Duration;

    #[tokio::test]
    async fn every_owner_kind_checks_content_and_every_tag_value_before_publication() {
        let keys = Keys::generate();
        let private = [RelayEntry {
            private: true,
            ..RelayEntry::public("wss://[fe80::1]:8080", true, true)
        }];
        let private_urls = BTreeSet::from([private[0].url.clone()]);
        let public_urls = BTreeSet::from(["wss://public.test".into()]);
        let mixed_urls = public_urls.union(&private_urls).cloned().collect();
        // A client with no relay objects cannot open sockets. Exercise the real
        // publish entry point: the mention error must precede transport failure.
        let config = SocialConfig::production(std::env::temp_dir().join(format!(
            "nosblox-owner-guard-{}",
            keys.public_key().to_hex()
        )));
        let policy = ConnectionPolicy::new(config.timeout);
        let service = SocialService {
            store: SnapshotStore::new(&config.data_dir),
            privacy_store: RelayPrivacyStore::new(&config.data_dir),
            zap: ZapFlow::new(ZapClient::production(), &config.data_dir, config.timeout),
            config,
            identity: LoadedIdentity::Local(keys.clone()),
            state: Mutex::new(ServiceState {
                social: StoredSocial::empty(&keys.public_key()),
                privacy: RelayPrivacy::default(),
            }),
            client: Client::builder()
                .websocket_transport(PolicyTransport::new(
                    policy.clone(),
                    TransportLimits::Social,
                ))
                .build(),
            auth: RelayAuth::new(Some(keys.clone()), policy.clone(), Duration::from_secs(1)),
            policy,
            signer: Mutex::new(SigningState {
                signer: Some(EventSigner::Local(keys.clone())),
                confirmed: false,
            }),
            logger: crate::diag::Logger::default(),
        };
        for kind in [Kind::Metadata, Kind::ContactList, Kind::RelayList] {
            for position in 0..4 {
                let mut values = vec!["x".to_string(), "safe".into(), "extra".into()];
                let content = if position == 0 {
                    r#"{"unknown":{"nested":"ws://[FE80:0:0:0:0:0:0:1]:8080"}}"#
                } else {
                    values[position - 1] = "FE80:0:0:0:0:0:0:1".into();
                    "{}"
                };
                let event = build_event(
                    keys.public_key(),
                    kind,
                    content.into(),
                    vec![Tag::parse(values).unwrap()],
                    None,
                )
                .finalize(&keys)
                .unwrap();
                for urls in [&public_urls, &mixed_urls] {
                    let error = service
                        .publish(&event, urls.clone(), &private)
                        .await
                        .unwrap_err();
                    assert_eq!(error.code, ErrorCode::PrivateRelayMentioned);
                    assert_eq!(error.code.as_str(), "PRIVATE_RELAY_MENTIONED");
                    assert_eq!(
                        serde_json::to_string(&error.code).unwrap(),
                        "\"PRIVATE_RELAY_MENTIONED\""
                    );
                    assert_eq!(
                        error.message,
                        "This would publish text that mentions one of your private relays, so nothing was sent. Remove that text with another Nostr app, or mark the relay public."
                    );
                }
                // The public guard changes nothing for M2 or private-only sends.
                assert!(validate_owner_publication(&event, &public_urls, &[]).is_ok());
                assert!(validate_owner_publication(&event, &private_urls, &private).is_ok());
                assert!(validate_owner_publication(&event, &BTreeSet::new(), &private).is_ok());
            }
            let safe = build_event(keys.public_key(), kind, "safe content".into(), vec![], None)
                .finalize(&keys)
                .unwrap();
            assert!(validate_owner_publication(&safe, &mixed_urls, &private).is_ok());
        }
    }

    #[test]
    fn signed_relay_list_excludes_private_urls_without_network() {
        let keys = Keys::generate();
        let relays = [
            RelayEntry::public("wss://both.test", true, true),
            RelayEntry::public("wss://read.test", true, false),
            RelayEntry::public("wss://write.test", false, true),
            RelayEntry {
                private: true,
                ..RelayEntry::public("wss://private.test", true, true)
            },
            RelayEntry {
                private: true,
                plaintext_confirmed: true,
                ..RelayEntry::public("ws://192.168.1.1", true, true)
            },
        ];
        let event = build_event(
            keys.public_key(),
            Kind::RelayList,
            String::new(),
            relay_list_tags(&relays).unwrap(),
            None,
        )
        .finalize(&keys)
        .unwrap();
        assert_eq!(event.kind, Kind::RelayList);
        event.verify().unwrap();
        let tags: Vec<_> = event
            .tags
            .iter()
            .map(|tag| tag.as_slice().to_vec())
            .collect();
        assert_eq!(
            tags,
            vec![
                vec!["r", "wss://both.test"],
                vec!["r", "wss://read.test", "read"],
                vec!["r", "wss://write.test", "write"],
            ]
        );
        assert!(!event.as_json().contains("wss://private.test"));
        assert!(!event.as_json().contains("ws://192.168.1.1"));
        assert!(relay_list_tags(&relays[3..]).unwrap().is_empty());
    }

    #[test]
    fn operation_urls_include_private_read_and_write_relays() {
        let keys = Keys::generate();
        let mut state = ServiceState {
            social: StoredSocial::empty(&keys.public_key()),
            privacy: RelayPrivacy::default(),
        };
        state.privacy.private_relays = vec![
            RelayEntry {
                private: true,
                plaintext_confirmed: true,
                ..RelayEntry::public("ws://192.168.1.1", true, false)
            },
            RelayEntry {
                private: true,
                ..RelayEntry::public("wss://private-write.test", false, true)
            },
        ];
        let mut config = SocialConfig::production(std::env::temp_dir());
        config.default_relays = vec![RelayEntry::public("wss://public.test", true, true)];
        config.discovery_relays = vec!["wss://discovery.test".into()];
        let policy = ConnectionPolicy::new(config.timeout);
        let service = SocialService {
            store: SnapshotStore::new(&config.data_dir),
            privacy_store: RelayPrivacyStore::new(&config.data_dir),
            zap: ZapFlow::new(ZapClient::production(), &config.data_dir, config.timeout),
            config,
            identity: LoadedIdentity::Local(keys.clone()),
            state: Mutex::new(state.clone()),
            client: Client::builder()
                .websocket_transport(PolicyTransport::new(
                    policy.clone(),
                    TransportLimits::Social,
                ))
                .build(),
            auth: RelayAuth::new(Some(keys.clone()), policy.clone(), Duration::from_secs(1)),
            policy,
            signer: Mutex::new(SigningState {
                signer: Some(EventSigner::Local(keys.clone())),
                confirmed: false,
            }),
            logger: crate::diag::Logger::default(),
        };
        assert_eq!(
            service.urls(&state, true, false),
            [
                "wss://public.test",
                "wss://discovery.test",
                "ws://192.168.1.1"
            ]
            .map(String::from)
            .into_iter()
            .collect()
        );
        assert_eq!(
            service.urls(&state, false, true),
            [
                "wss://public.test",
                "wss://discovery.test",
                "wss://private-write.test"
            ]
            .map(String::from)
            .into_iter()
            .collect()
        );
        state.privacy.private_only = true;
        assert_eq!(
            service.urls(&state, true, false),
            BTreeSet::from(["ws://192.168.1.1".into()])
        );
        assert_eq!(
            service.urls(&state, false, true),
            BTreeSet::from(["wss://private-write.test".into()])
        );
        assert_eq!(
            service.urls(&state, true, true),
            BTreeSet::from(["ws://192.168.1.1".into(), "wss://private-write.test".into()])
        );
    }
}
