//! Explicit private-presence consent. Received status stays in SignalService memory.
use crate::social::SocialHub;
use nosblox_social::{
    signal::{new_id, PresenceState, MAX_PRESENCE_RECIPIENTS},
    ContactPresence, ErrorCode, IdentityKind, IdentitySummary, SignalService, SocialError,
    SocialSnapshot,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, OpenOptions},
    future::Future,
    io::{Read, Write},
    path::Path,
    sync::{mpsc, Arc},
    time::Duration,
};
use tauri::ipc::{InvokeBody, InvokeResponseBody, IpcResponse};

const SETTINGS_FILE: &str = "presence-settings.json";
const MAX_SETTINGS_BYTES: u64 = 8192;
const REFRESH: Duration = Duration::from_secs(4 * 60);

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
    settings: PresenceSettings,
    error: Option<String>,
    task: Option<PresenceTask>,
}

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
struct Deadline {
    cancel: mpsc::Sender<()>,
    abort: Box<dyn Fn() + Send>,
}
impl Drop for Deadline {
    fn drop(&mut self) {
        let _ = self.cancel.send(());
        (self.abort)();
    }
}
pub(crate) async fn bounded<T: Send + 'static>(
    duration: Duration,
    future: impl Future<Output = Result<T, String>> + Send + 'static,
) -> Result<T, String> {
    let task = tauri::async_runtime::spawn(future);
    let abort = task.inner().abort_handle();
    let on_drop = abort.clone();
    let (cancel, wait) = mpsc::channel();
    std::thread::spawn(move || {
        if wait.recv_timeout(duration).is_err() {
            abort.abort();
        }
    });
    let _guard = Deadline {
        cancel,
        abort: Box::new(move || on_drop.abort()),
    };
    task.await
        .map_err(|_| "RELAY_UNREACHABLE: Online status did not finish in time.".to_string())?
}

#[derive(Debug, Default)]
pub(crate) struct PresenceView {
    pub enabled: bool,
    pub shared: Vec<BTreeMap<String, String>>,
    pub contacts: Vec<ContactPresence>,
    pub live: bool,
}
impl IpcResponse for PresenceView {
    fn body(self) -> tauri::Result<InvokeResponseBody> {
        let InvokeBody::Json(mut value) = InvokeBody::Json(
            InvokeResponseBody::Json(
                r#"{"enabled":false,"shared":[],"contacts":[],"live":false}"#.into(),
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
        value.body()
    }
}

impl SocialHub {
    pub(crate) fn stop_presence_task(&self) {
        self.presence.lock().unwrap().task.take();
    }

    async fn ensure_presence_settings(&self, identity: &IdentitySummary) -> Result<(), String> {
        if self.presence.lock().unwrap().owner.as_deref() == Some(&identity.pubkey) {
            return Ok(());
        }
        let path = self.social_config()?.data_dir.join(SETTINGS_FILE);
        let loaded = tauri::async_runtime::spawn_blocking(move || PresenceSettings::load(&path))
            .await
            .map_err(|_| settings_error())?;
        let mut runtime = self.presence.lock().unwrap();
        runtime.task.take();
        runtime.owner = Some(identity.pubkey.clone());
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

    async fn persist_presence(&self, settings: PresenceSettings) -> Result<(), String> {
        let path = self.social_config()?.data_dir.join(SETTINGS_FILE);
        let saved = settings.clone();
        tauri::async_runtime::spawn_blocking(move || saved.save(&path))
            .await
            .map_err(|_| io_error())??;
        let mut runtime = self.presence.lock().unwrap();
        runtime.settings = settings;
        runtime.error = None;
        Ok(())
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
            if let Some(signal) = self.signal.lock().await.clone() {
                let _ = self.refresh_presence_with(signal).await;
            }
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
                let _mutation = hub.identity_mutation.lock().await;
                if !hub.presence.lock().unwrap().settings.enabled {
                    break;
                }
                let _ = match Box::pin(hub.signal_locked()).await {
                    Ok(signal) => hub.refresh_presence_with(signal).await,
                    Err(error) => Err(error),
                };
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
            self.start_presence_task();
            if let Some(signal) = self.signal.lock().await.clone() {
                let _ = self.refresh_presence_with(signal).await;
            }
        }
    }

    pub(crate) async fn refresh_presence_with(
        &self,
        signal: Arc<SignalService>,
    ) -> Result<(), String> {
        let shared = self.presence.lock().unwrap().settings.shared.clone();
        let packages = Arc::clone(&self.packages);
        bounded(self.social_config()?.timeout, async move {
            signal
                .start_presence()
                .await
                .map_err(|error| error.to_string())?;
            if shared.is_empty() {
                return Ok(());
            }
            // A failed or unverified status lookup shares no game title.
            let playing = packages.playing().await.unwrap_or(None);
            let (state, id, title) = match playing {
                Some((id, title)) => (PresenceState::Playing, Some(id), Some(title)),
                None => (PresenceState::Online, None, None),
            };
            let recipients = shared
                .iter()
                .map(|key| nosblox_social::parse_public_key(key))
                .collect::<nosblox_social::Result<Vec<_>>>()
                .map_err(|error| error.to_string())?;
            let report = signal
                .send_presence(&recipients, state, id, title)
                .await
                .map_err(|error| error.to_string())?;
            if report
                .recipients
                .iter()
                .any(|entry| entry.accepted_by.is_empty())
            {
                return Err(
                    "PRESENCE_DELIVERY: Your online status could not reach every chosen friend."
                        .into(),
                );
            }
            Ok(())
        })
        .await
    }

    async fn offline_presence(&self, shared: Vec<String>) -> Result<(), String> {
        if shared.is_empty() {
            return Ok(());
        }
        let Some(signal) = self.signal.lock().await.clone() else {
            return Ok(());
        };
        bounded(self.social_config()?.timeout, async move {
            let recipients = shared
                .iter()
                .map(|key| nosblox_social::parse_public_key(key))
                .collect::<nosblox_social::Result<Vec<_>>>()
                .map_err(|error| error.to_string())?;
            signal
                .send_presence(&recipients, PresenceState::Offline, None, None)
                .await
                .map_err(|error| error.to_string())?;
            Ok(())
        })
        .await
    }

    pub(crate) async fn stop_hub_presence_locked(&self) {
        self.stop_presence_task();
        let settings = self.presence.lock().unwrap().settings.clone();
        if settings.enabled {
            let _ = self.offline_presence(settings.shared).await;
        }
        if let Some(signal) = self.signal.lock().await.clone() {
            signal.stop_presence().await;
        }
        *self.presence.lock().unwrap() = PresenceRuntime::default();
    }

    pub(crate) async fn unpick_presence_locked(&self, pubkey: &str) -> Result<(), String> {
        let mut settings = self.presence.lock().unwrap().settings.clone();
        let key = nosblox_social::parse_public_key(pubkey)
            .map_err(|error| error.to_string())?
            .to_hex();
        if !settings.shared.contains(&key) {
            return Ok(());
        }
        // Signal allowlist still contains the contact here. Offline is best
        // effort; failure must not preserve their sharing consent.
        if settings.enabled {
            let _ = self.offline_presence(vec![key.clone()]).await;
        }
        settings.shared.retain(|entry| entry != &key);
        self.persist_presence(settings).await
    }

    pub(crate) async fn prune_presence_locked(
        &self,
        snapshot: &SocialSnapshot,
    ) -> Result<(), String> {
        let settings = self.presence.lock().unwrap().settings.clone();
        for key in settings.shared {
            if !snapshot
                .contacts
                .iter()
                .any(|contact| contact.pubkey == key)
            {
                self.unpick_presence_locked(&key).await?;
            }
        }
        Ok(())
    }

    pub(crate) async fn presence_get(self: &Arc<Self>) -> Result<PresenceView, String> {
        let _mutation = self.identity_mutation.lock().await;
        let Some(identity) = self.loaded_identity_locked().await? else {
            return Ok(PresenceView::default());
        };
        let summary = identity.summary();
        self.ensure_presence_settings(&summary).await?;
        if let Some(error) = self.presence.lock().unwrap().error.clone() {
            return Err(error);
        }
        if summary.kind == IdentityKind::Local {
            self.service_locked().await?;
        }
        self.presence_view(summary.kind).await
    }

    async fn presence_view(&self, kind: IdentityKind) -> Result<PresenceView, String> {
        let settings = {
            let runtime = self.presence.lock().unwrap();
            if let Some(error) = &runtime.error {
                return Err(error.clone());
            }
            runtime.settings.clone()
        };
        let mut view = PresenceView {
            enabled: settings.enabled && kind == IdentityKind::Local,
            ..PresenceView::default()
        };
        for key in settings.shared {
            let public =
                nosblox_social::parse_public_key(&key).map_err(|error| error.to_string())?;
            view.shared.push(BTreeMap::from([
                ("pubkey".into(), key),
                ("npub".into(), nosblox_social::npub(&public)),
            ]));
        }
        if kind == IdentityKind::Local {
            if let Some(signal) = self.signal.lock().await.clone() {
                if view.enabled {
                    view.contacts = signal.presence(nosblox_social::util::unix_now());
                    view.live = signal.presence_live();
                }
            }
        }
        Ok(view)
    }

    pub(crate) async fn presence_set(
        self: &Arc<Self>,
        enabled: bool,
        shared: Vec<String>,
    ) -> Result<PresenceView, String> {
        let _mutation = self.identity_mutation.lock().await;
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
        let shared = validate_shared(shared, &service.snapshot().await)?;
        let previous = self.presence.lock().unwrap().settings.clone();
        self.persist_presence(PresenceSettings {
            enabled,
            shared: shared.clone(),
        })
        .await?;
        let removed = if previous.enabled {
            previous
                .shared
                .into_iter()
                .filter(|key| !enabled || !shared.contains(key))
                .collect()
        } else {
            vec![]
        };
        let offline = self.offline_presence(removed).await;
        if enabled {
            self.start_presence_task();
            let signal = self.signal_locked().await?;
            let refresh = self.refresh_presence_with(signal).await;
            refresh?;
        } else {
            self.stop_presence_task();
            if let Some(signal) = self.signal.lock().await.clone() {
                signal.stop_presence().await;
            }
        }
        offline?;
        self.presence_view(summary.kind).await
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
) -> Result<PresenceView, String> {
    hub.presence_set(enabled, shared).await
}

#[cfg(test)]
#[path = "presence_tests.rs"]
mod tests;
