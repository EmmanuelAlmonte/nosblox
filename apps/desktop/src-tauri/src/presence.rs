//! Explicit private-presence consent. Received status stays in SignalService memory.
use crate::social::SocialHub;
use nosblox_social::{
    signal::{new_id, PresenceState, MAX_PRESENCE_RECIPIENTS},
    ContactPresence, ErrorCode, IdentityKind, IdentitySummary, LoadedIdentity, PresenceRelay,
    SignalService, SocialError, SocialSnapshot,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, OpenOptions},
    future::{poll_fn, Future},
    io::{Read, Write},
    path::Path,
    sync::atomic::Ordering,
    sync::{mpsc, Arc},
    task::Poll,
    time::Duration,
};
use tauri::ipc::{InvokeBody, InvokeResponseBody, IpcResponse};

const SETTINGS_FILE: &str = "presence-settings.json";
const MAX_SETTINGS_BYTES: u64 = 8192;
const REFRESH: Duration = Duration::from_secs(4 * 60);
/// Sender pools per batch: one, plus one replacement after a stalled send.
const MAX_PRESENCE_SENDERS: usize = 2;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PresenceSettings {
    pub enabled: bool,
    pub shared: Vec<String>,
}

fn settings_error() -> String {
    "PRESENCE_SETTINGS: Online status is off because its saved settings cannot be read safely. Choose your friends and save again.".into()
}

fn io_error() -> String {
    "IO: Your online status settings could not be saved.".into()
}

fn hex_key(key: &str) -> bool {
    key.len() == 64
        && key
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

impl PresenceSettings {
    pub(crate) fn load(path: &Path) -> Result<Self, String> {
        let mut file = match fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default())
            }
            Err(_) => return Err(settings_error()),
        };
        let metadata = file.metadata().map_err(|_| settings_error())?;
        if !metadata.is_file() || metadata.len() > MAX_SETTINGS_BYTES {
            return Err(settings_error());
        }
        let mut text = String::new();
        (&mut file)
            .take(MAX_SETTINGS_BYTES + 1)
            .read_to_string(&mut text)
            .map_err(|_| settings_error())?;
        if text.len() as u64 > MAX_SETTINGS_BYTES {
            return Err(settings_error());
        }
        // With this schema every value is a scalar or an array of hex strings.
        // Count structural colons too: serde's JSON value otherwise silently
        // accepts duplicate keys, which is unsuitable for sharing consent.
        let (mut quoted, mut escaped, mut colons) = (false, false, 0);
        for byte in text.bytes() {
            if escaped {
                escaped = false;
                continue;
            }
            if quoted && byte == b'\\' {
                escaped = true;
                continue;
            }
            if byte == b'"' {
                quoted = !quoted;
            }
            if !quoted && byte == b':' {
                colons += 1;
            }
        }
        if colons != 3 {
            return Err(settings_error());
        }
        let InvokeBody::Json(value) = InvokeBody::Json(
            InvokeResponseBody::Json(text)
                .deserialize()
                .map_err(|_| settings_error())?,
        ) else {
            return Err(settings_error());
        };
        let object = value.as_object().ok_or_else(settings_error)?;
        if object.len() != 3 || value["version"].as_u64() != Some(1) {
            return Err(settings_error());
        }
        let enabled = value["enabled"].as_bool().ok_or_else(settings_error)?;
        let shared = value["shared"].as_array().ok_or_else(settings_error)?;
        if shared.len() > MAX_PRESENCE_RECIPIENTS {
            return Err(settings_error());
        }
        let shared: Vec<String> = shared
            .iter()
            .map(|key| {
                key.as_str()
                    .filter(|key| hex_key(key))
                    .map(str::to_owned)
                    .ok_or_else(settings_error)
            })
            .collect::<Result<_, _>>()?;
        if shared.iter().collect::<BTreeSet<_>>().len() != shared.len() {
            return Err(settings_error());
        }
        Ok(Self { enabled, shared })
    }

    pub(crate) fn save(&self, path: &Path) -> Result<(), String> {
        let parent = path
            .parent()
            .filter(|parent| parent.is_absolute())
            .ok_or_else(io_error)?;
        fs::create_dir_all(parent).map_err(|_| io_error())?;
        let InvokeResponseBody::Json(shared) =
            self.shared.clone().body().map_err(|_| io_error())?
        else {
            return Err(io_error());
        };
        let text = format!(
            r#"{{"version":1,"enabled":{},"shared":{shared}}}"#,
            self.enabled
        );
        let temp = parent.join(format!(".presence-{}.tmp", new_id()));
        let result = (|| {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)
                .map_err(|_| io_error())?;
            file.write_all(text.as_bytes()).map_err(|_| io_error())?;
            file.sync_all().map_err(|_| io_error())?;
            drop(file);
            // Windows readers may briefly hold the destination open.
            for attempt in 0..5 {
                match fs::rename(&temp, path) {
                    Ok(()) => {
                        #[cfg(unix)]
                        fs::File::open(parent)
                            .and_then(|file| file.sync_all())
                            .map_err(|_| io_error())?;
                        return Ok(());
                    }
                    Err(error)
                        if cfg!(windows)
                            && error.kind() == std::io::ErrorKind::PermissionDenied
                            && attempt < 4 =>
                    {
                        std::thread::sleep(Duration::from_millis(10))
                    }
                    Err(_) => return Err(io_error()),
                }
            }
            Err(io_error())
        })();
        let _ = fs::remove_file(temp);
        result
    }
}

pub(crate) fn validate_shared(
    shared: Vec<String>,
    snapshot: &SocialSnapshot,
) -> Result<Vec<String>, String> {
    if shared.len() > MAX_PRESENCE_RECIPIENTS {
        return Err("SIGNAL_INVALID: Choose at most 64 friends.".into());
    }
    if shared.iter().any(|key| !hex_key(key)) {
        return Err("INVALID_KEY: Choose a friend's public key.".into());
    }
    if shared.iter().any(|key| {
        !snapshot
            .contacts
            .iter()
            .any(|contact| &contact.pubkey == key)
    }) {
        return Err("SIGNAL_NOT_CONTACT: Choose people on your current friends list.".into());
    }
    let mut keys: Vec<_> = shared
        .into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    keys.sort();
    Ok(keys)
}

#[derive(Default)]
pub(crate) struct PresenceRuntime {
    owner: Option<String>,
    pub(crate) settings: PresenceSettings,
    error: Option<String>,
    dirty: bool,
    task: Option<PresenceTask>,
    active: Option<tauri::async_runtime::Sender<()>>,
    #[cfg(test)]
    start: Option<TestPresenceStart>,
    #[cfg(test)]
    fail_save: bool,
    #[cfg(test)]
    send: Option<TestPresenceSend>,
    /// Tests: the hub's steps of a social change, in order (`SocialHub::step`).
    #[cfg(test)]
    steps: Option<Arc<std::sync::Mutex<Vec<String>>>>,
}

#[cfg(test)]
type TestPresenceStart = Arc<dyn Fn() -> crate::signal::Lookup<'static, ()> + Send + Sync>;

#[cfg(test)]
type TestPresenceSend = Arc<
    dyn Fn(String, PresenceState) -> crate::signal::Lookup<'static, nosblox_social::PresenceReport>
        + Send
        + Sync,
>;

struct PresenceTask {
    cancel: mpsc::Sender<()>,
    task: tauri::async_runtime::JoinHandle<()>,
}
impl Drop for PresenceTask {
    fn drop(&mut self) {
        let _ = self.cancel.send(());
        self.task.abort();
    }
}

// Tauri already supplies the runtime, but does not re-export Tokio timers.
// A cancellable standard-library timer avoids adding a production dependency.
struct Deadline(mpsc::Sender<()>);
impl Drop for Deadline {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}
pub(crate) async fn bounded<T: Send + 'static>(
    duration: Duration,
    future: impl Future<Output = Result<T, String>> + Send + 'static,
) -> Result<T, String> {
    let (cancel, wait) = mpsc::channel();
    let (expired, mut deadline) = tauri::async_runtime::channel(1);
    std::thread::spawn(move || {
        if wait.recv_timeout(duration) == Err(mpsc::RecvTimeoutError::Timeout) {
            let _ = expired.blocking_send(());
        }
    });
    let _guard = Deadline(cancel);
    let mut future = std::pin::pin!(future);
    // Poll in place: cancelling a batch drops its network future before the
    // sender lock is released, rather than leaving an aborted child scheduled.
    poll_fn(|cx| {
        if deadline.poll_recv(cx).is_ready() {
            return Poll::Ready(Err(
                "RELAY_UNREACHABLE: Online status did not finish in time.".into(),
            ));
        }
        future.as_mut().poll(cx)
    })
    .await
}

pub(crate) fn public_friends(shared: Vec<String>) -> Result<Vec<BTreeMap<String, String>>, String> {
    shared
        .into_iter()
        .map(|key| {
            let public =
                nosblox_social::parse_public_key(&key).map_err(|error| error.to_string())?;
            Ok(BTreeMap::from([
                ("pubkey".into(), key),
                ("npub".into(), nosblox_social::npub(&public)),
            ]))
        })
        .collect()
}

fn presence_delivery(report: nosblox_social::PresenceReport) -> Result<(), String> {
    if report.recipients.len() == 1 && !report.recipients[0].accepted_by.is_empty() {
        Ok(())
    } else {
        Err("PRESENCE_DELIVERY: No relay accepted the status.".into())
    }
}

/// One refresh or final offline status, snapshotted under the hub lock and
/// delivered off it. Removed friends retain their old contact admission.
pub(crate) struct PresenceBatch {
    identity: Option<LoadedIdentity>,
    snapshot: SocialSnapshot,
    shared: Vec<String>,
    /// `SocialHub::presence_epoch` when the batch was read. Any later change of
    /// consent, identity, relays or contacts stops the batch.
    epoch: u64,
    /// Refresh subscription; offline batches do not start one.
    signal: Option<Arc<SignalService>>,
}

fn superseded() -> String {
    "PRESENCE_DELIVERY: Your online status changed before it reached every chosen friend.".into()
}

#[derive(Debug, Default)]
pub(crate) struct PresenceView {
    pub enabled: bool,
    pub shared: Vec<BTreeMap<String, String>>,
    pub contacts: Vec<ContactPresence>,
    pub live: bool,
    /// Per read relay: whether it carries friends' status, and if not, why
    /// (S7.2a rule 4). Empty while sharing is off.
    pub relays: Vec<PresenceRelay>,
    pub settings_error: Option<String>,
}
impl IpcResponse for PresenceView {
    fn body(self) -> tauri::Result<InvokeResponseBody> {
        let InvokeBody::Json(mut value) = InvokeBody::Json(
            InvokeResponseBody::Json(
                r#"{"enabled":false,"shared":[],"contacts":[],"live":false,"relays":[],"settingsError":null}"#
                    .into(),
            )
            .deserialize()?,
        ) else {
            return Err(
                std::io::Error::new(std::io::ErrorKind::InvalidData, "JSON required").into(),
            );
        };
        value["enabled"] = self.enabled.body()?.deserialize()?;
        value["shared"] = self.shared.body()?.deserialize()?;
        value["contacts"] = self.contacts.body()?.deserialize()?;
        value["live"] = self.live.body()?.deserialize()?;
        value["relays"] = self.relays.body()?.deserialize()?;
        value["settingsError"] = self.settings_error.body()?.deserialize()?;
        value.body()
    }
}

#[derive(Debug)]
pub(crate) struct PresenceSetResult {
    pub presence: PresenceView,
    pub offline_undelivered: Vec<BTreeMap<String, String>>,
    pub status_error: Option<String>,
}
impl IpcResponse for PresenceSetResult {
    fn body(self) -> tauri::Result<InvokeResponseBody> {
        let InvokeBody::Json(mut value) = InvokeBody::Json(
            InvokeResponseBody::Json(
                r#"{"presence":{},"offlineUndelivered":[],"statusError":null}"#.into(),
            )
            .deserialize()?,
        ) else {
            return Err(std::io::Error::other("JSON required").into());
        };
        value["presence"] = self.presence.body()?.deserialize()?;
        value["offlineUndelivered"] = self.offline_undelivered.body()?.deserialize()?;
        value["statusError"] = self.status_error.body()?.deserialize()?;
        value.body()
    }
}

impl SocialHub {
    pub(crate) fn stop_presence_task(&self) {
        self.presence.lock().unwrap().task.take();
    }

    /// Tests: records one step of a social change, if a test asked for them.
    #[cfg(test)]
    pub(crate) fn step(&self, step: &str) {
        let steps = self.presence.lock().unwrap().steps.clone();
        if let Some(steps) = steps {
            steps.lock().unwrap().push(step.into());
        }
    }

    async fn ensure_presence_settings(&self, identity: &IdentitySummary) -> Result<(), String> {
        if self.presence.lock().unwrap().owner.as_deref() == Some(&identity.pubkey) {
            return Ok(());
        }
        let path = self.social_config()?.data_dir.join(SETTINGS_FILE);
        let loaded = tauri::async_runtime::spawn_blocking(move || PresenceSettings::load(&path))
            .await
            .map_err(|_| settings_error())?;
        self.presence_epoch.fetch_add(1, Ordering::SeqCst);
        let mut runtime = self.presence.lock().unwrap();
        runtime.task.take();
        runtime.owner = Some(identity.pubkey.clone());
        runtime.dirty = false;
        match loaded {
            Ok(settings) => {
                runtime.settings = settings;
                runtime.error = None;
            }
            Err(error) => {
                runtime.settings = PresenceSettings::default();
                runtime.error = Some(error);
            }
        }
        Ok(())
    }

    pub(crate) async fn persist_presence(&self, settings: PresenceSettings) -> Result<(), String> {
        // Consent changes take effect before I/O. A locked destination must
        // never bring a revoked friend back into the sending set, and a refresh
        // read under the earlier choice stops before its next friend.
        {
            let mut runtime = self.presence.lock().unwrap();
            // Retrying the same dirty save is not a new consent change. It
            // must not cut an offline batch from this already-applied choice.
            if runtime.settings != settings {
                self.presence_epoch.fetch_add(1, Ordering::SeqCst);
            }
            runtime.settings = settings.clone();
            runtime.dirty = true;
        }
        let result = async {
            #[cfg(test)]
            if self.presence.lock().unwrap().fail_save {
                return Err(io_error());
            }
            let path = self.social_config()?.data_dir.join(SETTINGS_FILE);
            tauri::async_runtime::spawn_blocking(move || settings.save(&path))
                .await
                .map_err(|_| io_error())?
        }
        .await;
        let mut runtime = self.presence.lock().unwrap();
        runtime.dirty = result.is_err();
        runtime.error = result.as_ref().err().cloned();
        result
    }

    pub(crate) async fn load_presence_locked(
        self: &Arc<Self>,
        identity: IdentitySummary,
        snapshot: &SocialSnapshot,
        resume: bool,
    ) {
        if let Err(error) = self.ensure_presence_settings(&identity).await {
            self.presence.lock().unwrap().error = Some(error);
            return;
        }
        if identity.kind != IdentityKind::Local {
            return;
        }
        if let Err(error) = self.prune_presence_locked(snapshot).await {
            self.presence.lock().unwrap().error = Some(error);
            return;
        }
        if resume && self.presence.lock().unwrap().settings.enabled {
            self.start_presence_task();
            self.refresh_presence_in_background_locked().await;
        }
    }

    /// The caller holds the hub lock. Reads one refresh under it and sends it
    /// in the background, so the caller's command does not wait for every
    /// friend (S8.1 hub lock). Starts nothing without a signaling service.
    async fn refresh_presence_in_background_locked(self: &Arc<Self>) {
        let Some(signal) = self.signal.lock().await.clone() else {
            return;
        };
        if let Ok(Some(batch)) = self.prepare_presence(signal).await {
            #[cfg(test)]
            self.step("refresh");
            let hub = Arc::clone(self);
            drop(tauri::async_runtime::spawn(async move {
                let _ = hub.deliver_presence(batch).await;
            }));
        }
    }

    /// Cancel the active startup, lookup or batch and drain its future before
    /// the social call. No network work survives this barrier; queued snapshots
    /// fail their epoch check without starting I/O.
    pub(crate) async fn supersede_presence(&self) {
        self.presence_epoch.fetch_add(1, Ordering::SeqCst);
        if let Some(cancel) = self.presence.lock().unwrap().active.take() {
            let _ = cancel.try_send(());
            self.presence_cut.store(true, Ordering::SeqCst);
        }
        drop(self.presence_send.lock().await);
        #[cfg(test)]
        self.step("supersede");
    }

    /// The caller holds the hub lock. If a change stopped a refresh before it
    /// reached every friend, one new refresh is read now and sent in the
    /// background with the current choices, relays and contacts.
    pub(crate) async fn resume_cut_presence_locked(self: &Arc<Self>) {
        if !self.presence_cut.swap(false, Ordering::SeqCst) {
            return;
        }
        let sharing = {
            let runtime = self.presence.lock().unwrap();
            runtime.settings.enabled && runtime.task.is_some()
        };
        if sharing {
            self.refresh_presence_in_background_locked().await;
        }
    }

    fn start_presence_task(self: &Arc<Self>) {
        let mut runtime = self.presence.lock().unwrap();
        if runtime.task.is_some() {
            return;
        }
        let weak = Arc::downgrade(self);
        let (cancel, wait) = mpsc::channel();
        let (ticks, mut tick) = tauri::async_runtime::channel(1);
        std::thread::spawn(move || {
            while wait.recv_timeout(REFRESH) == Err(mpsc::RecvTimeoutError::Timeout) {
                if ticks.blocking_send(()).is_err() {
                    break;
                }
            }
        });
        let task = tauri::async_runtime::spawn(async move {
            while tick.recv().await.is_some() {
                let Some(hub) = weak.upgrade() else {
                    break;
                };
                let batch = {
                    let _mutation = hub.identity_mutation.lock().await;
                    if !hub.presence.lock().unwrap().settings.enabled {
                        break;
                    }
                    match Box::pin(hub.signal_locked()).await {
                        Ok(signal) => hub.prepare_presence(signal).await,
                        Err(error) => Err(error),
                    }
                };
                // The hub lock is free while the friends are sent to.
                if let Ok(Some(batch)) = batch {
                    let _ = hub.deliver_presence(batch).await;
                }
            }
        });
        runtime.task = Some(PresenceTask { cancel, task });
    }

    pub(crate) async fn resume_presence_if_idle_locked(self: &Arc<Self>, kind: IdentityKind) {
        let idle = {
            let runtime = self.presence.lock().unwrap();
            kind == IdentityKind::Local
                && runtime.settings.enabled
                && runtime.error.is_none()
                && runtime.task.is_none()
        };
        if idle {
            self.presence_cut.store(false, Ordering::SeqCst);
            self.start_presence_task();
            self.refresh_presence_in_background_locked().await;
        }
    }

    /// S5.3 / P4.7: a supervised session started or ended, so the shared status is
    /// sent now instead of at the next 4-minute refresh. Starts nothing: with
    /// sharing off, no refresh task or no running signaling service it does nothing.
    /// The refresh is read under the hub lock and sent in the background: the
    /// port command that asked does not wait for every friend (S8.1 hub lock).
    pub(crate) async fn refresh_presence_now(self: &Arc<Self>) -> Result<(), String> {
        let _mutation = self.identity_mutation.lock().await;
        let sharing = {
            let runtime = self.presence.lock().unwrap();
            runtime.settings.enabled && runtime.task.is_some()
        };
        if sharing {
            self.refresh_presence_in_background_locked().await;
        }
        Ok(())
    }

    /// Tests: one whole refresh in place, read and sent by the caller.
    #[cfg(test)]
    pub(crate) async fn refresh_presence_with(
        self: &Arc<Self>,
        signal: Arc<SignalService>,
    ) -> Result<(), String> {
        match self.prepare_presence(signal).await? {
            Some(batch) => self.deliver_presence(batch).await,
            None => Ok(()),
        }
    }

    /// Snapshot admission, consent, identity and the receiving service under
    /// the hub lock. Subscription startup and playing lookup run at delivery.
    /// None while sharing is off.
    pub(crate) async fn prepare_presence(
        self: &Arc<Self>,
        signal: Arc<SignalService>,
    ) -> Result<Option<PresenceBatch>, String> {
        let snapshot = self.presence_snapshot().await?;
        // Repeat admission on every refresh, even when pruning could not save.
        let _ = self.prune_presence_locked(&snapshot).await;
        let settings = self.presence.lock().unwrap().settings.clone();
        if !settings.enabled {
            return Ok(None);
        }
        Ok(Some(PresenceBatch {
            identity: self.loaded_identity_locked().await.ok().flatten(),
            snapshot,
            shared: settings.shared,
            epoch: self.presence_epoch.load(Ordering::SeqCst),
            signal: Some(signal),
        }))
    }

    /// Register and poll a batch off the hub lock. A social change cancels it
    /// and waits for its future to be dropped before calling the social service.
    async fn run_presence<T>(
        &self,
        epoch: u64,
        work: impl Future<Output = Result<T, String>>,
    ) -> Result<T, String> {
        if self.presence_epoch.load(Ordering::SeqCst) != epoch {
            self.presence_cut.store(true, Ordering::SeqCst);
            return Err(superseded());
        }
        let _sending = self.presence_send.lock().await;
        let (cancel, mut cancelled) = tauri::async_runtime::channel(1);
        {
            let mut runtime = self.presence.lock().unwrap();
            if self.presence_epoch.load(Ordering::SeqCst) != epoch {
                self.presence_cut.store(true, Ordering::SeqCst);
                return Err(superseded());
            }
            runtime.active = Some(cancel);
        }
        let result = {
            let mut work = std::pin::pin!(work);
            poll_fn(|cx| {
                if cancelled.poll_recv(cx).is_ready() {
                    return Poll::Ready(Err(superseded()));
                }
                work.as_mut().poll(cx)
            })
            .await
        }; // Drop the network future before releasing presence_send.
        self.presence.lock().unwrap().active.take();
        result
    }

    pub(crate) async fn deliver_presence(
        self: &Arc<Self>,
        batch: PresenceBatch,
    ) -> Result<(), String> {
        self.run_presence(batch.epoch, async {
            let timeout = self.social_config()?.timeout;
            let signal = batch.signal.expect("a refresh has a receiving service");
            #[cfg(test)]
            let start = self.presence.lock().unwrap().start.clone();
            #[cfg(test)]
            let started = if let Some(start) = start {
                bounded(timeout, start()).await
            } else {
                bounded(timeout, async move {
                    signal.start_presence().await.map_err(|e| e.to_string())
                })
                .await
            };
            #[cfg(not(test))]
            let started = bounded(timeout, async move {
                signal.start_presence().await.map_err(|e| e.to_string())
            })
            .await;
            let packages = Arc::clone(&self.packages);
            let playing = bounded(timeout, async move { packages.playing().await })
                .await
                .unwrap_or(None);
            let (state, id, title) = match playing {
                Some((id, title)) => (PresenceState::Playing, Some(id), Some(title)),
                None => (PresenceState::Online, None, None),
            };
            let failed = self
                .send_presence_keys(
                    batch.identity,
                    batch.shared,
                    &batch.snapshot,
                    state,
                    id,
                    title,
                    Some(batch.epoch),
                )
                .await;
            started?;
            if failed.is_empty() {
                Ok(())
            } else {
                Err(
                    "PRESENCE_DELIVERY: Your online status could not reach every chosen friend."
                        .into(),
                )
            }
        })
        .await
    }

    pub(crate) async fn prepare_offline_locked(
        self: &Arc<Self>,
        shared: Vec<String>,
        snapshot: SocialSnapshot,
    ) -> Option<PresenceBatch> {
        if shared.is_empty() {
            return None;
        }
        Some(PresenceBatch {
            identity: self.loaded_identity_locked().await.ok().flatten(),
            snapshot,
            shared,
            epoch: self.presence_epoch.load(Ordering::SeqCst),
            signal: None,
        })
    }

    pub(crate) async fn deliver_offline(
        self: &Arc<Self>,
        batch: Option<PresenceBatch>,
    ) -> Vec<String> {
        let Some(batch) = batch else {
            return vec![];
        };
        let shared = batch.shared.clone();
        self.run_presence(batch.epoch, async {
            Ok(self
                .send_presence_keys(
                    batch.identity,
                    batch.shared,
                    &batch.snapshot,
                    PresenceState::Offline,
                    None,
                    None,
                    Some(batch.epoch),
                )
                .await)
        })
        .await
        .unwrap_or(shared)
    }

    /// One sender pool for the whole batch, one recipient at a time, each send
    /// bounded by the configured timeout. A send that times out retires its
    /// sender, whose connections may be wedged, and the next recipient gets a
    /// fresh one, at most MAX_PRESENCE_SENDERS per batch. With `epoch`, the
    /// batch stops before the next recipient once the hub's epoch differs.
    /// The caller holds `presence_send`. Returns the keys not delivered.
    #[allow(clippy::too_many_arguments)] // One status, its recipients and its admission.
    async fn send_presence_keys(
        self: &Arc<Self>,
        identity: Option<LoadedIdentity>,
        shared: Vec<String>,
        snapshot: &SocialSnapshot,
        state: PresenceState,
        id: Option<String>,
        title: Option<String>,
        epoch: Option<u64>,
    ) -> Vec<String> {
        if shared.is_empty() {
            return vec![];
        }
        let identity = match identity {
            Some(identity) if identity.public_key().to_hex() == snapshot.owner => identity,
            _ => return shared,
        };
        let timeout = match self.social_config() {
            Ok(config) => config.timeout,
            Err(_) => return shared,
        };
        #[cfg(test)]
        let injected = self.presence.lock().unwrap().send.clone();
        let (mut sender, mut started) = (None::<Arc<SignalService>>, 0);
        let mut failed = Vec::new();
        let mut keys = shared.into_iter().take(MAX_PRESENCE_RECIPIENTS);
        while let Some(key) = keys.next() {
            if epoch.is_some_and(|epoch| self.presence_epoch.load(Ordering::SeqCst) != epoch) {
                self.presence_cut.store(true, Ordering::SeqCst);
                failed.push(key);
                failed.extend(keys.by_ref());
                break;
            }
            let recipient = match nosblox_social::parse_public_key(&key) {
                Ok(recipient)
                    if snapshot
                        .contacts
                        .iter()
                        .any(|contact| contact.pubkey == key) =>
                {
                    recipient
                }
                _ => {
                    failed.push(key);
                    continue;
                }
            };
            #[cfg(test)]
            if let Some(send) = injected.clone() {
                let attempt = send(key.clone(), state);
                if bounded(timeout, async move { presence_delivery(attempt.await?) })
                    .await
                    .is_err()
                {
                    failed.push(key);
                }
                continue;
            }
            let signal = match sender.clone() {
                Some(signal) => signal,
                None if started < MAX_PRESENCE_SENDERS => {
                    started += 1;
                    let hub = Arc::clone(self);
                    let (identity, snapshot) = (identity.clone(), snapshot.clone());
                    // A fresh, nonexistent store path loads empty state without
                    // writing; this service only ever sends ephemeral presence.
                    let start = async move { hub.start_presence_sender(identity, &snapshot).await };
                    match bounded(timeout, start).await {
                        Ok(signal) => {
                            sender = Some(Arc::clone(&signal));
                            signal
                        }
                        Err(_) => {
                            failed.push(key);
                            failed.extend(keys.by_ref());
                            break;
                        }
                    }
                }
                None => {
                    failed.push(key);
                    failed.extend(keys.by_ref());
                    break;
                }
            };
            let sending = Arc::clone(&signal);
            let (id, title) = (id.clone(), title.clone());
            let send = async move {
                Ok(sending
                    .send_presence(&[recipient], state, id, title)
                    .await
                    .map_err(|error| error.to_string()))
            };
            match bounded(timeout, send).await {
                Ok(report) => {
                    if report.and_then(presence_delivery).is_err() {
                        failed.push(key);
                    }
                }
                Err(_) => {
                    failed.push(key);
                    sender = None;
                    // Shut it down off the hub lock; it may be stuck on a relay.
                    drop(tauri::async_runtime::spawn(bounded(timeout, async move {
                        signal.shutdown().await;
                        Ok(())
                    })));
                }
            }
        }
        if let Some(signal) = sender {
            let _ = bounded(timeout, async move {
                signal.shutdown().await;
                Ok(())
            })
            .await;
        }
        failed
    }

    /// Capture exit's last status before stopping services. No network here.
    pub(crate) async fn stop_hub_presence_locked(self: &Arc<Self>) -> Option<PresenceBatch> {
        self.stop_presence_task();
        self.supersede_presence().await;
        let settings = self.presence.lock().unwrap().settings.clone();
        let batch = if settings.enabled {
            match self.presence_snapshot().await {
                Ok(snapshot) => self.prepare_offline_locked(settings.shared, snapshot).await,
                Err(_) => None,
            }
        } else {
            None
        };
        {
            let mut runtime = self.presence.lock().unwrap();
            runtime.owner = None;
            runtime.settings = PresenceSettings::default();
            runtime.error = None;
            runtime.dirty = false;
        }
        self.presence_cut.store(false, Ordering::SeqCst);
        batch
    }

    pub(crate) async fn prune_presence_locked(
        self: &Arc<Self>,
        snapshot: &SocialSnapshot,
    ) -> Result<(), String> {
        let (settings, dirty) = {
            let mut runtime = self.presence.lock().unwrap();
            let before = runtime.settings.shared.len();
            runtime.settings.shared.retain(|key| {
                snapshot
                    .contacts
                    .iter()
                    .any(|contact| &contact.pubkey == key)
            });
            let changed = runtime.settings.shared.len() != before;
            if changed {
                self.presence_epoch.fetch_add(1, Ordering::SeqCst);
            }
            runtime.dirty |= changed;
            (runtime.settings.clone(), runtime.dirty)
        };
        if dirty {
            self.persist_presence(settings).await
        } else {
            Ok(())
        }
    }

    pub(crate) async fn presence_get(self: &Arc<Self>) -> Result<PresenceView, String> {
        let _mutation = self.identity_mutation.lock().await;
        let Some(identity) = self.loaded_identity_locked().await? else {
            return Ok(PresenceView::default());
        };
        let summary = identity.summary();
        self.ensure_presence_settings(&summary).await?;
        if summary.kind == IdentityKind::Local {
            self.service_locked().await?;
        }
        self.presence_view(summary.kind).await
    }

    async fn presence_view(&self, kind: IdentityKind) -> Result<PresenceView, String> {
        let (settings, settings_error) = {
            let runtime = self.presence.lock().unwrap();
            (runtime.settings.clone(), runtime.error.clone())
        };
        let mut view = PresenceView {
            enabled: settings.enabled && kind == IdentityKind::Local,
            settings_error,
            ..PresenceView::default()
        };
        view.shared = public_friends(settings.shared)?;
        if kind == IdentityKind::Local {
            if let Some(signal) = self.signal.lock().await.clone() {
                if view.enabled {
                    view.contacts = signal.presence(nosblox_social::util::unix_now());
                    view.live = signal.presence_live();
                    view.relays = signal.presence_relays();
                }
            }
        }
        Ok(view)
    }

    pub(crate) async fn presence_set(
        self: &Arc<Self>,
        enabled: bool,
        shared: Vec<String>,
    ) -> Result<PresenceSetResult, String> {
        let mutation = self.identity_mutation.lock().await;
        let identity = self
            .loaded_identity_locked()
            .await?
            .ok_or_else(|| "IDENTITY_MISSING: Add an identity first.".to_string())?;
        let summary = identity.summary();
        // Match the crate's admission before startup, file writes or lookups.
        if enabled && summary.kind != IdentityKind::Local {
            let (code, message) = if summary.kind == IdentityKind::Remote {
                (ErrorCode::IdentityRemote, "Invites need a key on this PC for now. Your signer app cannot encrypt them yet.")
            } else {
                (ErrorCode::IdentityReadOnly, "This identity has no secret key. Import it to send or decrypt signaling messages.")
            };
            return Err(SocialError::new(code, message).to_string());
        }
        // Turning off or unpicking on a cold hub must not first announce the
        // saved online status while the service starts.
        let service = self.service_for_presence_settings_locked().await?;
        self.ensure_presence_settings(&summary).await?;
        let snapshot = service.snapshot().await;
        // Remove every stale pick before validation or any status send. A save
        // error is retained for presence_get; this change retries the safe set.
        let _ = self.prune_presence_locked(&snapshot).await;
        let shared = validate_shared(shared, &snapshot)?;
        let previous = self.presence.lock().unwrap().settings.clone();
        if !enabled {
            self.stop_presence_task();
        }
        let saved = self
            .persist_presence(PresenceSettings {
                enabled,
                shared: shared.clone(),
            })
            .await;
        let removed = if previous.enabled {
            previous
                .shared
                .into_iter()
                .filter(|key| !enabled || !shared.contains(key))
                .collect()
        } else {
            vec![]
        };
        self.supersede_presence().await;
        let stop_epoch = self.presence_epoch.load(Ordering::SeqCst);
        let stop = if !enabled {
            self.signal.lock().await.clone()
        } else {
            None
        };
        // Consent already applies in memory, so a failed save still starts sharing
        // (reported as settingsError); the IO error is returned afterwards.
        let batch = if enabled {
            self.start_presence_task();
            match self.signal_locked().await {
                Ok(signal) => self.prepare_presence(signal).await,
                Err(error) => Err(error),
            }
        } else {
            Ok(None)
        };
        // Preparation may retry a dirty settings save and raise the epoch.
        // Snapshot offline after that too, so this change cannot cut itself.
        let offline = self.prepare_offline_locked(removed, snapshot).await;
        // The friends are sent to without the hub lock. Read the view back under it.
        drop(mutation);
        let offline_undelivered = self.deliver_offline(offline).await;
        if let Some(signal) = stop {
            // Serialize subscription teardown with all presence work as well.
            let epoch = stop_epoch;
            let timeout = self.social_config()?.timeout;
            let _ = self
                .run_presence(
                    epoch,
                    bounded(timeout, async move {
                        signal.stop_presence().await;
                        Ok(())
                    }),
                )
                .await;
        }
        let status_error = match batch {
            Ok(Some(batch)) => self.deliver_presence(batch).await.err(),
            Ok(None) => None,
            Err(error) => Some(error),
        };
        let _mutation = self.identity_mutation.lock().await;
        saved?;
        Ok(PresenceSetResult {
            presence: self.presence_view(summary.kind).await?,
            offline_undelivered: public_friends(offline_undelivered)?,
            status_error,
        })
    }
}

#[tauri::command]
pub(crate) async fn presence_get(
    hub: tauri::State<'_, Arc<SocialHub>>,
) -> Result<PresenceView, String> {
    hub.presence_get().await
}
#[tauri::command]
pub(crate) async fn presence_set(
    hub: tauri::State<'_, Arc<SocialHub>>,
    enabled: bool,
    shared: Vec<String>,
) -> Result<PresenceSetResult, String> {
    hub.presence_set(enabled, shared).await
}

#[cfg(test)]
#[path = "presence_tests.rs"]
mod tests;
