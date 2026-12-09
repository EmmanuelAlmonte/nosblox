//! Typed identity and friends commands with blocking identity disk I/O.
use crate::presence::{public_friends, PresenceBatch, PresenceRuntime};
use crate::signal::{CliPackages, PackageLookup};
use nosblox_social::diag::{LockWait, OperationGuard};
use nosblox_social::{
    remote::{self, AuthUrlSink},
    ErrorCode, IdentityStore, IdentitySummary, ProfileEdit, PublishReport, RelayEntry,
    SocialConfig, SocialError, SocialService, SocialSnapshot, SyncReport,
};
use nosblox_social::{IdentityKind, SignalConfig, SignalService};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicU64},
    sync::{Arc, Mutex as StdMutex, Weak},
};
use tauri::async_runtime::Mutex;
use tauri::ipc::{InvokeBody, InvokeResponseBody, IpcResponse};
use tauri::Emitter;

#[derive(Debug)]
pub(crate) struct UnfollowReport {
    pub report: PublishReport,
    pub offline_undelivered: Vec<BTreeMap<String, String>>,
}
impl std::ops::Deref for UnfollowReport {
    type Target = PublishReport;
    fn deref(&self) -> &Self::Target {
        &self.report
    }
}
impl IpcResponse for UnfollowReport {
    fn body(self) -> tauri::Result<InvokeResponseBody> {
        let InvokeBody::Json(mut value) = InvokeBody::Json(self.report.body()?.deserialize()?)
        else {
            return Err(std::io::Error::other("JSON required").into());
        };
        value["offlineUndelivered"] = self.offline_undelivered.body()?.deserialize()?;
        value.body()
    }
}

struct Ready {
    store: Option<IdentityStore>,
    config: SocialConfig,
    /// Tests only: the identity a hub without a platform store runs as. A test
    /// replaces it to change the identity (`replace_loaded_identity`).
    #[cfg(test)]
    loaded: StdMutex<Option<nosblox_social::LoadedIdentity>>,
    /// Tests only: the LNURL client of zap tips. Production hubs have no such
    /// member: their service always uses `ZapClient::for_build()` (the production
    /// client, or the regtest lab's in a `zap-lab` build).
    #[cfg(test)]
    zap_client: Option<nosblox_social::zap_http::ZapClient>,
}

/// The event `invites_changed` sends; src/api/tauri.ts listens for it.
pub(crate) const INVITES_CHANGED: &str = "invites://changed";

pub(crate) struct SocialHub {
    init: Result<Ready, String>,
    service: Mutex<Option<Arc<SocialService>>>,
    pub(crate) identity_mutation: Mutex<Option<&'static str>>,
    pub(crate) signal: Mutex<Option<Arc<SignalService>>>,
    pub(crate) packages: Arc<dyn PackageLookup>,
    pub(crate) presence: StdMutex<PresenceRuntime>,
    /// One status batch at a time, whoever sends it. A refresh sends to the
    /// chosen friends under this lock and without `identity_mutation`, so the
    /// other commands do not wait for it (S8.1 hub lock).
    pub(crate) presence_send: Mutex<()>,
    /// Raised by every change of consent, identity, relays or contacts. A
    /// refresh that was read before the change stops before its next friend.
    pub(crate) presence_epoch: AtomicU64,
    /// A refresh was stopped that way before it reached every friend.
    pub(crate) presence_cut: AtomicBool,
    /// The id of the tip session this hub opened last (zap.rs). Only an id: the
    /// session itself lives in the social service.
    pub(crate) zap_session: StdMutex<Option<String>>,
    app: StdMutex<Option<tauri::AppHandle>>,
    auth_url: StdMutex<Option<String>>,
    /// A join-details watch runs (signal.rs `spawn_details_watch`).
    pub(crate) details_watch: AtomicBool,
}

struct HubAuthSink(Weak<SocialHub>);

impl AuthUrlSink for HubAuthSink {
    fn auth_url(&self, url: String) {
        let Some(hub) = self.0.upgrade() else {
            return;
        };
        let Ok(parsed) = tauri::Url::parse(&url) else {
            return;
        };
        let Some(host) = parsed.host_str() else {
            return;
        };
        let mut latest = hub.auth_url.lock().unwrap();
        *latest = Some(url.clone());
        let app = hub.app.lock().unwrap().clone();
        if let Some(app) = app {
            let payload = BTreeMap::from([("host", host), ("url", url.as_str())]);
            let _ = app.emit("social://auth-url", payload);
        }
    }
}

fn decide_auth_url(latest: Option<&str>, url: &str) -> Result<(), String> {
    let valid = latest == Some(url)
        && tauri::Url::parse(url)
            .is_ok_and(|parsed| parsed.scheme() == "https" && parsed.host_str().is_some());
    if valid {
        Ok(())
    } else {
        Err(SocialError::new(
            ErrorCode::InvalidSignerUri,
            "That approval link did not come from your signer app.",
        )
        .to_string())
    }
}

/// `%LOCALAPPDATA%` on Windows, `~/Library/Application Support` on macOS, and
/// an absolute `XDG_DATA_HOME` (or `~/.local/share`) on Linux.
pub(crate) fn local_data_root(var: &impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, String> {
    let root = if cfg!(target_os = "macos") {
        var("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
    } else if cfg!(target_os = "linux") {
        var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| {
                var("HOME")
                    .map(|home| PathBuf::from(home).join(".local/share"))
                    .filter(|path| path.is_absolute())
            })
    } else {
        var("LOCALAPPDATA").map(PathBuf::from)
    };
    root.ok_or_else(|| {
        SocialError::new(ErrorCode::Io, "The local app data folder is unavailable.").to_string()
    })
}

#[cfg(windows)]
fn platform_store(dir: PathBuf) -> IdentityStore {
    IdentityStore::windows(dir)
}

#[cfg(target_os = "macos")]
fn platform_store(dir: PathBuf) -> IdentityStore {
    IdentityStore::macos(dir)
}

#[cfg(target_os = "linux")]
fn platform_store(dir: PathBuf) -> IdentityStore {
    IdentityStore::linux(dir)
}

/// A regtest lab build (cargo feature `zap-lab`) started without the lab's data
/// folder or without the lab relay. A fixed sentence with its own code; it is not a
/// code of `nosblox-social`.
pub(crate) const LAB_ENV_REQUIRED: &str =
    "LAB_ENV_REQUIRED: The lab build needs its own data folder and local relays. Start it with the lab script.";

/// The lab data folder's name, and the file its parent folder holds: the lab folder
/// made by `lab/lightning/setup.ps1`. The default nosblox folder has neither.
const LAB_DATA_FOLDER: &str = "app-data";
const LAB_CA_FILE: &str = "ca.der";
/// The only relay address of a lab build: this PC by its IPv4 literal, with a port.
const LAB_RELAY_PREFIX: &str = "ws://127.0.0.1:";

/// The social configuration of this build. A normal build reads the environment
/// hooks only when `debug`. A build whose tips are not on mainnet follows the lab
/// rule of `config_for`: the social crate's own build decides, so the lab client
/// never runs with the normal configuration, whichever crate's feature was named.
pub(crate) fn config_from(
    var: impl Fn(&str) -> Option<OsString>,
    debug: bool,
) -> Result<SocialConfig, String> {
    let lab = nosblox_social::zap::build_network_name() != "mainnet";
    config_for(var, debug, lab)
}

/// `config_from` with the lab rule as an argument, so both rules are tested in
/// every build. `lab` comes from how the social crate was built alone: no
/// variable, file or IPC field sets it.
fn config_for(
    var: impl Fn(&str) -> Option<OsString>,
    debug: bool,
    lab: bool,
) -> Result<SocialConfig, String> {
    if lab {
        return lab_config(var);
    }
    let override_dir = debug.then(|| var("NOSBLOX_DATA_DIR")).flatten();
    let dir = match override_dir {
        Some(dir) => PathBuf::from(dir).join("social"),
        None => local_data_root(&var)?.join("nosblox").join("social"),
    };
    if !dir.is_absolute() {
        return Err(SocialError::new(ErrorCode::Io, "data directory must be absolute").to_string());
    }
    let mut config = SocialConfig::production(dir);
    if debug {
        config.allow_loopback_ws =
            var("NOSBLOX_SOCIAL_ALLOW_LOOPBACK").as_deref() == Some(std::ffi::OsStr::new("1"));
        if let Some(relays) = var("NOSBLOX_SOCIAL_RELAYS") {
            let relays = relays.into_string().map_err(|_| {
                SocialError::new(
                    ErrorCode::InvalidRelayUrl,
                    "Enter a secure relay URL (wss://).",
                )
                .to_string()
            })?;
            config.default_relays = relays
                .split(',')
                .map(|url| RelayEntry::public(url.trim(), true, true))
                .collect();
            config.discovery_relays.clear();
        }
    }
    Ok(config)
}

/// The lab rule. A lab build never opens the default data folder, which holds the
/// player's real identity, and never contacts a relay outside this PC:
///
/// - `NOSBLOX_DATA_DIR` is required, absolute, without `..`, and not the default
///   nosblox folder by its spelling;
/// - it is the lab's own data folder, whatever its spelling: it is named
///   `app-data` and the folder it is in holds a file `ca.der` (read from the disk);
/// - `NOSBLOX_SOCIAL_RELAYS` is required, and every relay in it is
///   `ws://127.0.0.1:<port>` and nothing more: no `localhost`, no `[::1]`, no path.
///   The social crate's transport refuses every other relay in a lab build;
/// - loopback relays are on and the discovery relays are cleared, whatever
///   `NOSBLOX_SOCIAL_ALLOW_LOOPBACK` says.
///
/// Anything else is `LAB_ENV_REQUIRED`. It never falls back to the default folder
/// or the default relays.
fn lab_config(var: impl Fn(&str) -> Option<OsString>) -> Result<SocialConfig, String> {
    let required = || LAB_ENV_REQUIRED.to_string();
    let dir = var("NOSBLOX_DATA_DIR")
        .map(PathBuf::from)
        .filter(|dir| {
            dir.is_absolute()
                && !dir
                    .components()
                    .any(|part| matches!(part, std::path::Component::ParentDir))
        })
        .ok_or_else(required)?;
    if let Ok(root) = local_data_root(&var) {
        if same_folder(&dir, &root.join("nosblox")) {
            return Err(required());
        }
    }
    let lab_folder = dir
        .file_name()
        .filter(|name| *name == std::ffi::OsStr::new(LAB_DATA_FOLDER))
        .and_then(|_| dir.parent());
    if !lab_folder.is_some_and(|folder| folder.join(LAB_CA_FILE).is_file()) {
        return Err(required());
    }
    let relays = var("NOSBLOX_SOCIAL_RELAYS")
        .and_then(|relays| relays.into_string().ok())
        .ok_or_else(required)?;
    let mut config = SocialConfig::production(dir.join("social"));
    config.allow_loopback_ws = true;
    config.default_relays = relays
        .split(',')
        .map(|url| {
            // The crate's own rule first, then the lab's on the normalized URL:
            // exactly the prefix and a port number.
            nosblox_social::relays::validate_relay_url(url, true)
                .ok()
                .filter(|normalized| {
                    normalized
                        .strip_prefix(LAB_RELAY_PREFIX)
                        .is_some_and(|port| {
                            port.bytes().all(|digit| digit.is_ascii_digit())
                                && port.parse::<u16>().is_ok_and(|port| port != 0)
                        })
                })
                .map(|normalized| RelayEntry::public(normalized, true, true))
                .ok_or_else(required)
        })
        .collect::<Result<_, _>>()?;
    config.discovery_relays.clear();
    Ok(config)
}

/// The same folder by its spelling, without reading the disk: the same parts, with
/// letter case ignored (Windows and the default macOS volume ignore it).
fn same_folder(a: &std::path::Path, b: &std::path::Path) -> bool {
    let parts = |path: &std::path::Path| -> Vec<String> {
        path.components()
            .map(|part| part.as_os_str().to_string_lossy().to_lowercase())
            .collect()
    };
    parts(a) == parts(b)
}

impl SocialHub {
    pub(crate) async fn lock_identity(
        &self,
        operation: &'static str,
        corr: Option<&str>,
    ) -> (OperationGuard<'_>, LockWait) {
        nosblox_social::diag::lock_timed(
            &self.identity_mutation,
            "identity.lock.wait",
            operation,
            corr,
        )
        .await
    }

    pub(crate) fn from_env() -> Arc<Self> {
        Self::from_config(config_from(
            |name| std::env::var_os(name),
            cfg!(debug_assertions),
        ))
    }

    fn from_config(config: Result<SocialConfig, String>) -> Arc<Self> {
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        let init = config.map(|config| Ready {
            store: Some(platform_store(config.data_dir.clone())),
            config,
            #[cfg(test)]
            loaded: StdMutex::new(None),
            #[cfg(test)]
            zap_client: None,
        });
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        let init = config.and_then(|_| {
            Err(SocialError::new(
                ErrorCode::ProtectFailed,
                "Identity storage is not supported on this platform.",
            )
            .to_string())
        });
        Arc::new(Self {
            init,
            service: Mutex::new(None),
            identity_mutation: Mutex::new(None),
            signal: Mutex::new(None),
            packages: Arc::new(CliPackages),
            presence: StdMutex::new(PresenceRuntime::default()),
            presence_send: Mutex::new(()),
            presence_epoch: AtomicU64::new(0),
            presence_cut: AtomicBool::new(false),
            zap_session: StdMutex::new(None),
            app: StdMutex::new(None),
            auth_url: StdMutex::new(None),
            details_watch: AtomicBool::new(false),
        })
    }

    pub(crate) fn set_app(&self, app: tauri::AppHandle) {
        *self.app.lock().unwrap() = Some(app);
    }

    /// Tells the window that the invite book changed without a window request (join
    /// details arrived, or the host sent them), so every page re-reads it at once.
    pub(crate) fn invites_changed(&self) {
        let app = self.app.lock().unwrap().clone();
        if let Some(app) = app {
            let _ = app.emit(INVITES_CHANGED, ());
        }
    }

    fn auth_sink(self: &Arc<Self>) -> Arc<dyn AuthUrlSink> {
        Arc::new(HubAuthSink(Arc::downgrade(self)))
    }

    fn open_auth_url_with(
        &self,
        url: &str,
        open: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut latest = self.auth_url.lock().unwrap();
        decide_auth_url(latest.as_deref(), url)?;
        open(url)?;
        *latest = None;
        Ok(())
    }

    #[cfg(all(test, windows))]
    fn new_for_tests(config: SocialConfig) -> Arc<Self> {
        Self::from_config(Ok(config))
    }

    /// Tests only. The service of this hub uses the build's own LNURL client
    /// (`ZapClient::for_build()`), as every hub outside tests does.
    #[cfg(test)]
    pub(crate) fn from_loaded(
        config: SocialConfig,
        identity: nosblox_social::LoadedIdentity,
        packages: Arc<dyn PackageLookup>,
    ) -> Arc<Self> {
        Self::from_loaded_parts(config, identity, packages, None)
    }

    /// Tests only: `from_loaded` with a test LNURL client for zap tips. This is the
    /// one place a hub can get another client. It is an argument: no configuration
    /// field, environment variable or build profile selects it (finding 05).
    #[cfg(test)]
    pub(crate) fn from_loaded_with_zap_client(
        config: SocialConfig,
        identity: nosblox_social::LoadedIdentity,
        packages: Arc<dyn PackageLookup>,
        zap_client: nosblox_social::zap_http::ZapClient,
    ) -> Arc<Self> {
        Self::from_loaded_parts(config, identity, packages, Some(zap_client))
    }

    #[cfg(test)]
    fn from_loaded_parts(
        config: SocialConfig,
        identity: nosblox_social::LoadedIdentity,
        packages: Arc<dyn PackageLookup>,
        zap_client: Option<nosblox_social::zap_http::ZapClient>,
    ) -> Arc<Self> {
        Arc::new(Self {
            init: Ok(Ready {
                store: None,
                config,
                loaded: StdMutex::new(Some(identity)),
                zap_client,
            }),
            service: Mutex::new(None),
            identity_mutation: Mutex::new(None),
            signal: Mutex::new(None),
            packages,
            presence: StdMutex::new(PresenceRuntime::default()),
            presence_send: Mutex::new(()),
            presence_epoch: AtomicU64::new(0),
            presence_cut: AtomicBool::new(false),
            zap_session: StdMutex::new(None),
            app: StdMutex::new(None),
            auth_url: StdMutex::new(None),
            details_watch: AtomicBool::new(false),
        })
    }

    /// Tests only: the identity changes, by the steps of `change_identity` (the
    /// running service stops, then a service for the new identity starts).
    #[cfg(test)]
    pub(crate) async fn replace_loaded_identity(
        self: &Arc<Self>,
        identity: nosblox_social::LoadedIdentity,
    ) -> Result<(), String> {
        let (_mutation, _) = self.lock_identity("replace_loaded_identity", None).await;
        *self.ready()?.loaded.lock().unwrap() = Some(identity);
        self.stop_service().await;
        self.start_stored(true).await.map(|_| ())
    }

    fn ready(&self) -> Result<&Ready, String> {
        self.init.as_ref().map_err(Clone::clone)
    }

    pub(crate) fn social_config(&self) -> Result<SocialConfig, String> {
        Ok(self.ready()?.config.clone())
    }

    async fn store_job<T: Send + 'static>(
        self: &Arc<Self>,
        job: impl FnOnce(&IdentityStore) -> nosblox_social::Result<T> + Send + 'static,
    ) -> Result<T, String> {
        self.ready()?;
        let hub = Arc::clone(self);
        tauri::async_runtime::spawn_blocking(move || {
            let store = hub.ready()?.store.as_ref().ok_or_else(|| {
                "PROTECT_FAILED: Identity storage is not supported on this platform.".to_string()
            })?;
            job(store).map_err(|e| e.to_string())
        })
        .await
        .map_err(|_| {
            SocialError::new(
                ErrorCode::Internal,
                "The identity operation could not finish.",
            )
            .to_string()
        })?
    }

    pub(crate) async fn loaded_identity_locked(
        self: &Arc<Self>,
    ) -> Result<Option<nosblox_social::LoadedIdentity>, String> {
        #[cfg(test)]
        if let Some(identity) = self.ready()?.loaded.lock().unwrap().clone() {
            return Ok(Some(identity));
        }
        self.store_job(IdentityStore::load).await
    }

    // The caller holds identity_mutation, including during startup and shutdown.
    async fn start_stored(
        self: &Arc<Self>,
        resume_presence: bool,
    ) -> Result<Option<Arc<SocialService>>, String> {
        let Some(identity) = self.loaded_identity_locked().await? else {
            return Ok(None);
        };
        let service = Arc::new(self.start_service(identity.clone()).await?);
        let snapshot = service.snapshot().await;
        // Invites are optional: a signaling failure must not take friends and
        // identity down with it. signal_locked retries and reports the error.
        let own = service.own_relays().await;
        let signal = self.start_signal(identity, &snapshot, own).await.ok();
        *self.signal.lock().await = signal;
        *self.service.lock().await = Some(Arc::clone(&service));
        self.load_presence_locked(service.identity(), resume_presence)
            .await;
        Ok(Some(service))
    }

    /// Outside tests the service always runs on the build's own LNURL client
    /// (`ZapClient::for_build()`: the production one, or the regtest lab's in a
    /// `zap-lab` build): this crate has no other constructor call.
    #[cfg(not(test))]
    async fn start_service(
        self: &Arc<Self>,
        identity: nosblox_social::LoadedIdentity,
    ) -> Result<SocialService, String> {
        let config = self.ready()?.config.clone();
        SocialService::start_with(config, identity, Some(self.auth_sink()))
            .await
            .map_err(|e| e.to_string())
    }

    /// Tests: the same, unless the hub was built by `from_loaded_with_zap_client`.
    #[cfg(test)]
    async fn start_service(
        self: &Arc<Self>,
        identity: nosblox_social::LoadedIdentity,
    ) -> Result<SocialService, String> {
        let ready = self.ready()?;
        let (config, auth) = (ready.config.clone(), Some(self.auth_sink()));
        match ready.zap_client.clone() {
            Some(client) => {
                SocialService::start_with_zap_client(config, identity, auth, client).await
            }
            None => SocialService::start_with(config, identity, auth).await,
        }
        .map_err(|e| e.to_string())
    }

    /// The service, started when an identity is stored. The identity lock is held
    /// only while the service starts or is copied, never by the caller afterwards.
    pub(crate) async fn optional_service(
        self: &Arc<Self>,
    ) -> Result<Option<Arc<SocialService>>, String> {
        let (_mutation, _) = self.lock_identity("optional_service", None).await;
        self.optional_service_locked().await
    }

    /// The running service, never started here and without the identity lock.
    pub(crate) async fn running_service(&self) -> Option<Arc<SocialService>> {
        self.service.lock().await.clone()
    }

    async fn optional_service_locked(
        self: &Arc<Self>,
    ) -> Result<Option<Arc<SocialService>>, String> {
        let current = self.service.lock().await.clone();
        match current {
            Some(service) => Ok(Some(service)),
            None => self.start_stored(true).await,
        }
    }

    #[cfg(all(test, windows))]
    async fn service(self: &Arc<Self>) -> Result<Arc<SocialService>, String> {
        self.optional_service().await?.ok_or_else(|| {
            SocialError::new(
                ErrorCode::IdentityMissing,
                "Create or import an identity first.",
            )
            .to_string()
        })
    }

    pub(crate) async fn service_locked(self: &Arc<Self>) -> Result<Arc<SocialService>, String> {
        self.optional_service_locked()
            .await?
            .ok_or_else(|| "IDENTITY_MISSING: Create or import an identity first.".into())
    }

    pub(crate) async fn service_for_presence_settings_locked(
        self: &Arc<Self>,
    ) -> Result<Arc<SocialService>, String> {
        if let Some(service) = self.service.lock().await.clone() {
            return Ok(service);
        }
        self.start_stored(false)
            .await?
            .ok_or_else(|| "IDENTITY_MISSING: Create or import an identity first.".into())
    }

    pub(crate) async fn presence_snapshot(&self) -> Result<SocialSnapshot, String> {
        let service = self.service.lock().await.clone().ok_or_else(|| {
            "SIGNAL_NOT_CONTACT: The current friends list is unavailable.".to_string()
        })?;
        Ok(service.snapshot().await)
    }

    pub(crate) async fn signal_locked(self: &Arc<Self>) -> Result<Arc<SignalService>, String> {
        let service = self.service_locked().await?;
        if let Some(signal) = self.signal.lock().await.clone() {
            return Ok(signal);
        }
        let identity = self
            .loaded_identity_locked()
            .await?
            .ok_or_else(|| "IDENTITY_MISSING: Create or import an identity first.".to_string())?;
        let own = service.own_relays().await;
        let signal = self
            .start_signal(identity, &service.snapshot().await, own)
            .await?;
        *self.signal.lock().await = Some(Arc::clone(&signal));
        Ok(signal)
    }

    /// The hub's signaling service: invites and received presence. `own` is
    /// the player's own relay list at this moment (`SocialService::own_relays`);
    /// only those relays and private ones are signed in to (S7.2a rule 1).
    async fn start_signal(
        &self,
        identity: nosblox_social::LoadedIdentity,
        snapshot: &SocialSnapshot,
        own: Vec<String>,
    ) -> Result<Arc<SignalService>, String> {
        self.start_signal_at(
            identity,
            snapshot,
            self.ready()?.config.data_dir.join("signal"),
            own,
        )
        .await
    }

    pub(crate) async fn start_presence_sender(
        &self,
        identity: nosblox_social::LoadedIdentity,
        snapshot: &SocialSnapshot,
    ) -> Result<Arc<SignalService>, String> {
        // No directory/file is created: a fresh store loads empty state, and
        // send_presence never saves it. Never share the invite store here.
        let path = self
            .ready()?
            .config
            .data_dir
            .join("presence-outbound")
            .join(nosblox_social::signal::new_id());
        // A sender only publishes status wraps, and a wrap is signed in only on
        // a private write relay (S7.2a rule 2): it is told no own relay.
        self.start_signal_at(identity, snapshot, path, vec![]).await
    }

    async fn start_signal_at(
        &self,
        identity: nosblox_social::LoadedIdentity,
        snapshot: &SocialSnapshot,
        data_dir: PathBuf,
        own: Vec<String>,
    ) -> Result<Arc<SignalService>, String> {
        let config = &self.ready()?.config;
        let allowlist = snapshot
            .contacts
            .iter()
            .map(|contact| nosblox_social::parse_public_key(&contact.pubkey))
            .collect::<nosblox_social::Result<_>>()
            .map_err(|e| e.to_string())?;
        let signal = SignalService::start_with_own(
            SignalConfig {
                data_dir,
                timeout: config.timeout,
                allow_loopback_ws: config.allow_loopback_ws,
                discovery_relays: config.discovery_relays.clone(),
            },
            identity,
            signal_relays(snapshot.relays.clone()),
            own,
            allowlist,
        )
        .await
        .map_err(|e| e.to_string())?;
        Ok(Arc::new(signal))
    }

    pub(crate) async fn invite_identity_locked(self: &Arc<Self>) -> Result<IdentityKind, String> {
        // Admission precedes service startup, book loading and package lookup.
        let current = self.service.lock().await.clone();
        let kind = match current {
            Some(service) => service.identity().kind,
            None => {
                self.loaded_identity_locked()
                    .await?
                    .ok_or_else(|| {
                        "IDENTITY_MISSING: Create or import an identity first.".to_string()
                    })?
                    .summary()
                    .kind
            }
        };
        if kind == IdentityKind::Remote {
            return Err("IDENTITY_REMOTE: Invites need a key on this PC for now. Your signer app cannot encrypt them yet.".into());
        }
        Ok(kind)
    }

    pub(crate) async fn writable_locked(self: &Arc<Self>) -> Result<(), String> {
        if self.invite_identity_locked().await? == IdentityKind::ReadOnly {
            return Err("IDENTITY_READ_ONLY: This identity is watch-only. Import its secret key to send invites.".into());
        }
        Ok(())
    }

    /// The first step of every social call that can change the player's relays,
    /// their mode or the contacts (sync, follow, unfollow, profile, relay save).
    /// The caller holds the hub lock, has the running service, and makes the
    /// social call next, then `refresh_signal`. A status refresh still sending
    /// in the background was read under the relays and contacts of before the
    /// call: it stops here, and none starts until the hub lock is free again,
    /// so no status is sent, and no sender signs in, with a relay list the
    /// call has replaced. Not earlier in a command: starting the service can
    /// itself start a refresh.
    async fn before_social_change(&self) {
        self.supersede_presence().await;
    }

    /// Brings signaling in line with the social snapshot before a social command
    /// returns. If signaling cannot follow, it is stopped (never left on an older
    /// relay or contact policy) and the social result still stands; the next
    /// invite command restarts it or reports why it cannot. A presence save
    /// error never replaces the social result: it stays in settingsError.
    /// The caller called `before_social_change` before its social call.
    pub(crate) async fn refresh_signal(
        self: &Arc<Self>,
        service: &SocialService,
        previous: &SocialSnapshot,
    ) -> Option<PresenceBatch> {
        let mut unpicked = Vec::new();
        let snapshot = service.snapshot().await;
        // S7.2a rule 1: signaling learns the own relays of this moment before
        // any other work of the change, so a relay that just left the player's
        // list is not signed in to while the rest runs. Nothing waits ahead of
        // it: the status refresh was cut before the social call.
        let current = self.signal.lock().await.clone();
        if let Some(signal) = current {
            let allowlist = snapshot
                .contacts
                .iter()
                .map(|contact| nosblox_social::parse_public_key(&contact.pubkey))
                .collect::<nosblox_social::Result<_>>();
            let applied = match allowlist {
                Ok(allowlist) => {
                    let applied = signal
                        .set_relays_with_own(
                            signal_relays(snapshot.relays.clone()),
                            service.own_relays().await,
                        )
                        .await
                        .is_ok();
                    // The contacts follow at once; this step is local.
                    signal.set_allowlist(allowlist).await;
                    applied
                }
                Err(_) => false,
            };
            if !applied {
                if let Some(signal) = self.signal.lock().await.take() {
                    signal.shutdown().await;
                }
            }
        }
        #[cfg(test)]
        self.step("signal");
        // Anyone who stopped being a friend (either side unfollowed) gets
        // Offline once, unless the player appears offline.
        let settings = self.presence.lock().unwrap().settings.clone();
        if !settings.appear_offline
            && service.identity().kind == nosblox_social::IdentityKind::Local
        {
            let now = crate::presence::friends(&snapshot);
            unpicked.extend(
                crate::presence::friends(previous)
                    .into_iter()
                    .filter(|key| !now.contains(key)),
            );
        } else {
            unpicked.clear();
        }
        unpicked.sort();
        unpicked.dedup();
        // Keep the old contact admission, but use today's relay roles (S7.2a).
        let mut admission = previous.clone();
        admission.relays = snapshot.relays;
        let batch = self.prepare_offline_locked(unpicked, admission).await;
        if batch.is_none() {
            self.resume_presence_if_idle_locked(service.identity().kind)
                .await;
            self.resume_cut_presence_locked().await;
        } else {
            self.presence_cut
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
        batch
    }

    async fn finish_social_presence(self: &Arc<Self>, batch: Option<PresenceBatch>) -> Vec<String> {
        let failed = self.deliver_offline(batch).await;
        let (_mutation, _) = self.lock_identity("finish_social_presence", None).await;
        if let Some(service) = self.running_service().await {
            self.resume_presence_if_idle_locked(service.identity().kind)
                .await;
        }
        self.resume_cut_presence_locked().await;
        failed
    }

    /// Lifecycle callers hold the hub lock. Detach here and clean up off it.
    pub(crate) async fn stop_service(self: &Arc<Self>) {
        let batch = self.stop_hub_presence_locked().await;
        let signal = self.signal.lock().await.take();
        let service = self.service.lock().await.take();
        let hub = Arc::clone(self);
        drop(tauri::async_runtime::spawn(async move {
            hub.finish_shutdown(batch, signal, service).await;
        }));
    }

    async fn finish_shutdown(
        self: &Arc<Self>,
        batch: Option<PresenceBatch>,
        signal: Option<Arc<SignalService>>,
        service: Option<Arc<SocialService>>,
    ) {
        let timeout = self
            .social_config()
            .map(|c| c.timeout)
            .unwrap_or(std::time::Duration::from_secs(8));
        // Service cleanup proceeds alongside offline delivery. The same limit
        // bounds the entire exit, even with 64 stalled recipients.
        let cleanup = tauri::async_runtime::spawn(crate::presence::bounded(timeout, async move {
            if let Some(signal) = signal {
                signal.shutdown().await;
            }
            if let Some(service) = service {
                service.shutdown().await;
            }
            Ok(())
        }));
        let hub = Arc::clone(self);
        let _ = crate::presence::bounded(timeout, async move {
            hub.deliver_offline(batch).await;
            Ok(())
        })
        .await;
        let _ = cleanup.await;
    }

    /// Exit keeps its event loop running until this callback, with one total
    /// deadline including lock acquisition. The callback is the only exit call.
    pub(crate) fn shutdown_for_exit(self: &Arc<Self>, done: impl FnOnce() + Send + 'static) {
        let hub = Arc::clone(self);
        let timeout = self
            .social_config()
            .map(|c| c.timeout)
            .unwrap_or(std::time::Duration::from_secs(8));
        drop(tauri::async_runtime::spawn(async move {
            let _ = crate::presence::bounded(timeout, async move {
                hub.shutdown().await;
                Ok(())
            })
            .await;
            done();
        }));
    }

    pub(crate) async fn shutdown(self: &Arc<Self>) {
        let (mutation, _) = self.lock_identity("shutdown", None).await;
        let batch = self.stop_hub_presence_locked().await;
        let signal = self.signal.lock().await.take();
        let service = self.service.lock().await.take();
        drop(mutation);
        self.finish_shutdown(batch, signal, service).await;
    }

    async fn change_identity(
        self: &Arc<Self>,
        job: impl FnOnce(&IdentityStore) -> nosblox_social::Result<IdentitySummary> + Send + 'static,
    ) -> Result<IdentitySummary, String> {
        let (_mutation, _) = self.lock_identity("change_identity", None).await;
        let summary = self.store_job(job).await?;
        self.stop_service().await;
        self.start_stored(true).await?;
        Ok(summary)
    }

    async fn identity_get(self: &Arc<Self>) -> Result<Option<IdentitySummary>, String> {
        self.store_job(|store| Ok(store.load()?.map(|identity| identity.summary())))
            .await
    }

    async fn identity_create(self: &Arc<Self>) -> Result<IdentitySummary, String> {
        self.change_identity(IdentityStore::create).await
    }

    async fn identity_connect_remote(
        self: &Arc<Self>,
        uri: String,
    ) -> Result<IdentitySummary, String> {
        let (_mutation, _) = self.lock_identity("identity_connect_remote", None).await;
        if self.store_job(IdentityStore::load).await?.is_some() {
            return Err(SocialError::new(
                ErrorCode::IdentityExists,
                "An identity is already stored. Remove it before importing another.",
            )
            .to_string());
        }
        let remote = remote::connect(&uri, &self.ready()?.config, Some(self.auth_sink()))
            .await
            .map_err(|e| e.to_string())?;
        let summary = self
            .store_job(move |store| store.store_remote(&remote))
            .await?;
        self.stop_service().await;
        self.start_stored(true).await?;
        Ok(summary)
    }

    async fn identity_import(self: &Arc<Self>, secret: String) -> Result<IdentitySummary, String> {
        self.change_identity(move |store| store.import_secret(&secret))
            .await
    }

    async fn identity_import_encrypted(
        self: &Arc<Self>,
        ncryptsec: String,
        password: String,
    ) -> Result<IdentitySummary, String> {
        self.change_identity(move |store| store.import_encrypted(&ncryptsec, &password))
            .await
    }

    async fn identity_watch(
        self: &Arc<Self>,
        public_key: String,
    ) -> Result<IdentitySummary, String> {
        self.change_identity(move |store| store.import_public(&public_key))
            .await
    }

    async fn identity_export_backup(self: &Arc<Self>, password: String) -> Result<String, String> {
        self.store_job(move |store| store.export_backup(&password))
            .await
    }

    async fn identity_remove(self: &Arc<Self>, confirmed: bool) -> Result<(), String> {
        if !confirmed {
            return Err("CONFIRMATION_REQUIRED: Confirm removal first.".into());
        }
        let (_mutation, _) = self.lock_identity("identity_remove", None).await;
        self.ready()?;
        self.stop_service().await;
        let state_file = self
            .ready()?
            .config
            .data_dir
            .join("signal")
            .join(nosblox_social::signal::SIGNAL_STATE_FILE);
        let presence_file = self.ready()?.config.data_dir.join("presence-settings.json");
        // The tip history is bound to the identity and removed with it (3.8).
        let zap_file = zap_history_file(&self.ready()?.config);
        self.store_job(move |store| {
            // Clear the status choice before removing the identity. A different
            // identity must never inherit the previous player's Appear offline.
            match std::fs::remove_file(presence_file) {
                Ok(()) => (),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                Err(error) => return Err(error.into()),
            }
            store.remove()?;
            for file in [state_file, zap_file] {
                match std::fs::remove_file(file) {
                    Ok(()) => (),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                    Err(error) => return Err(error.into()),
                }
            }
            Ok(())
        })
        .await
    }

    pub(crate) async fn social_get(self: &Arc<Self>) -> Result<Option<SocialSnapshot>, String> {
        match self.optional_service().await? {
            Some(service) => Ok(Some(service.snapshot().await)),
            None => Ok(None),
        }
    }

    pub(crate) async fn social_sync(self: &Arc<Self>) -> Result<SyncReport, String> {
        let (mutation, _) = self.lock_identity("social_sync", None).await;
        let service = self.service_locked().await?;
        let previous = service.snapshot().await;
        self.before_social_change().await;
        let result = service.sync().await.map_err(|e| e.to_string());
        let batch = self.refresh_signal(&service, &previous).await;
        drop(mutation);
        self.finish_social_presence(batch).await;
        result
    }

    pub(crate) async fn social_follow(
        self: &Arc<Self>,
        target: String,
        petname: Option<String>,
    ) -> Result<PublishReport, String> {
        let (mutation, _) = self.lock_identity("social_follow", None).await;
        let service = self.service_locked().await?;
        let previous = service.snapshot().await;
        self.before_social_change().await;
        let result = service
            .follow(&target, petname)
            .await
            .map_err(|e| e.to_string());
        let batch = self.refresh_signal(&service, &previous).await;
        drop(mutation);
        self.finish_social_presence(batch).await;
        result
    }

    pub(crate) async fn social_unfollow(
        self: &Arc<Self>,
        pubkey: String,
    ) -> Result<UnfollowReport, String> {
        let (mutation, _) = self.lock_identity("social_unfollow", None).await;
        let service = self.service_for_presence_settings_locked().await?;
        let previous = service.snapshot().await;
        self.before_social_change().await;
        nosblox_social::parse_public_key(&pubkey).map_err(|e| e.to_string())?;
        let result = service.unfollow(&pubkey).await.map_err(|e| e.to_string());
        let batch = self.refresh_signal(&service, &previous).await;
        drop(mutation);
        let offline_undelivered =
            public_friends(self.finish_social_presence(batch).await).unwrap_or_default();
        result.map(|report| UnfollowReport {
            report,
            offline_undelivered,
        })
    }

    pub(crate) async fn social_profile_update(
        self: &Arc<Self>,
        edit: ProfileEdit,
    ) -> Result<PublishReport, String> {
        let (mutation, _) = self.lock_identity("social_profile_update", None).await;
        let service = self.service_locked().await?;
        let previous = service.snapshot().await;
        self.before_social_change().await;
        let result = service
            .update_profile(edit)
            .await
            .map_err(|e| e.to_string());
        // The save reads the relays first and can adopt a newer relay list of
        // the owner, like every other social call: signaling follows it too.
        let batch = self.refresh_signal(&service, &previous).await;
        drop(mutation);
        self.finish_social_presence(batch).await;
        result
    }

    pub(crate) async fn social_relays_set(
        self: &Arc<Self>,
        relays: Vec<RelayEntry>,
    ) -> Result<PublishReport, String> {
        let (mutation, _) = self.lock_identity("social_relays_set", None).await;
        let service = self.service_locked().await?;
        let previous = service.snapshot().await;
        self.before_social_change().await;
        let result = service.set_relays(relays).await.map_err(|e| e.to_string());
        let batch = self.refresh_signal(&service, &previous).await;
        drop(mutation);
        self.finish_social_presence(batch).await;
        result
    }
}

/// `<social data>/zaps.json`: one entry per invoice shown, for this identity only.
pub(crate) fn zap_history_file(config: &SocialConfig) -> PathBuf {
    config
        .data_dir
        .join(nosblox_social::zap_history::ZAP_HISTORY_FILE)
}

/// Signaling holds at most MAX_RELAYS relays: every private relay first (S7.1b),
/// then public relays in snapshot order. A social snapshot may hold up to
/// MAX_RELAYS public relays plus private ones.
pub(crate) fn signal_relays(relays: Vec<RelayEntry>) -> Vec<RelayEntry> {
    let (private, public): (Vec<_>, Vec<_>) = relays.into_iter().partition(|r| r.private);
    let room = nosblox_social::MAX_RELAYS.saturating_sub(private.len());
    private
        .into_iter()
        .take(nosblox_social::MAX_RELAYS)
        .chain(public.into_iter().take(room))
        .collect()
}

#[tauri::command]
pub(crate) async fn identity_get(
    hub: tauri::State<'_, Arc<SocialHub>>,
) -> Result<Option<IdentitySummary>, String> {
    hub.identity_get().await
}

#[tauri::command]
pub(crate) async fn identity_create(
    hub: tauri::State<'_, Arc<SocialHub>>,
) -> Result<IdentitySummary, String> {
    hub.identity_create().await
}

#[tauri::command]
pub(crate) async fn identity_connect_remote(
    hub: tauri::State<'_, Arc<SocialHub>>,
    uri: String,
) -> Result<IdentitySummary, String> {
    hub.identity_connect_remote(uri).await
}

#[tauri::command]
pub(crate) async fn signer_open_auth_url(
    hub: tauri::State<'_, Arc<SocialHub>>,
    url: String,
) -> Result<(), String> {
    let hub = Arc::clone(hub.inner());
    tauri::async_runtime::spawn_blocking(move || {
        hub.open_auth_url_with(&url, crate::admit::open_signer_approval)
    })
    .await
    .map_err(|_| "OPEN_FAILED: The browser could not be opened.".to_string())?
}

#[tauri::command]
pub(crate) async fn identity_import(
    hub: tauri::State<'_, Arc<SocialHub>>,
    secret: String,
) -> Result<IdentitySummary, String> {
    hub.identity_import(secret).await
}

#[tauri::command]
pub(crate) async fn identity_import_encrypted(
    hub: tauri::State<'_, Arc<SocialHub>>,
    ncryptsec: String,
    password: String,
) -> Result<IdentitySummary, String> {
    hub.identity_import_encrypted(ncryptsec, password).await
}

#[tauri::command]
pub(crate) async fn identity_watch(
    hub: tauri::State<'_, Arc<SocialHub>>,
    public_key: String,
) -> Result<IdentitySummary, String> {
    hub.identity_watch(public_key).await
}

#[tauri::command]
pub(crate) async fn identity_export_backup(
    hub: tauri::State<'_, Arc<SocialHub>>,
    password: String,
) -> Result<String, String> {
    hub.identity_export_backup(password).await
}

#[tauri::command]
pub(crate) async fn identity_remove(
    hub: tauri::State<'_, Arc<SocialHub>>,
    confirmed: bool,
) -> Result<(), String> {
    hub.identity_remove(confirmed).await
}

#[tauri::command]
pub(crate) async fn social_get(
    hub: tauri::State<'_, Arc<SocialHub>>,
) -> Result<Option<SocialSnapshot>, String> {
    hub.social_get().await
}

#[tauri::command]
pub(crate) async fn social_sync(
    hub: tauri::State<'_, Arc<SocialHub>>,
) -> Result<SyncReport, String> {
    hub.social_sync().await
}

#[tauri::command]
pub(crate) async fn social_follow(
    hub: tauri::State<'_, Arc<SocialHub>>,
    target: String,
    petname: Option<String>,
) -> Result<PublishReport, String> {
    hub.social_follow(target, petname).await
}

#[tauri::command]
pub(crate) async fn social_unfollow(
    hub: tauri::State<'_, Arc<SocialHub>>,
    pubkey: String,
) -> Result<UnfollowReport, String> {
    hub.social_unfollow(pubkey).await
}

#[tauri::command]
pub(crate) async fn social_profile_update(
    hub: tauri::State<'_, Arc<SocialHub>>,
    edit: ProfileEdit,
) -> Result<PublishReport, String> {
    hub.social_profile_update(edit).await
}

#[tauri::command]
pub(crate) async fn social_relays_set(
    hub: tauri::State<'_, Arc<SocialHub>>,
    relays: Vec<RelayEntry>,
) -> Result<PublishReport, String> {
    hub.social_relays_set(relays).await
}

#[cfg(test)]
#[path = "social_tests.rs"]
mod social_tests;
