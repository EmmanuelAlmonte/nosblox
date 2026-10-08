//! Typed identity and friends commands with blocking identity disk I/O.
use nosblox_social::{
    remote::{self, AuthUrlSink},
    ErrorCode, IdentityStore, IdentitySummary, ProfileEdit, PublishReport, RelayEntry,
    SocialConfig, SocialError, SocialService, SocialSnapshot, SyncReport,
};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::PathBuf,
    sync::{Arc, Mutex as StdMutex, Weak},
};
use tauri::async_runtime::Mutex;
use tauri::Emitter;

struct Ready {
    store: IdentityStore,
    config: SocialConfig,
}

pub(crate) struct SocialHub {
    init: Result<Ready, String>,
    service: Mutex<Option<Arc<SocialService>>>,
    identity_mutation: Mutex<()>,
    app: StdMutex<Option<tauri::AppHandle>>,
    auth_url: StdMutex<Option<String>>,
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

fn config_from(
    var: impl Fn(&str) -> Option<OsString>,
    debug: bool,
) -> Result<SocialConfig, String> {
    let override_dir = debug.then(|| var("NOSBLOX_DATA_DIR")).flatten();
    let dir = match override_dir {
        Some(dir) => PathBuf::from(dir).join("social"),
        None => PathBuf::from(var("LOCALAPPDATA").ok_or_else(|| {
            SocialError::new(ErrorCode::Io, "The local app data folder is unavailable.").to_string()
        })?)
        .join("nosblox")
        .join("social"),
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
                .map(|url| RelayEntry {
                    url: url.trim().to_string(),
                    read: true,
                    write: true,
                })
                .collect();
            config.discovery_relays.clear();
        }
    }
    Ok(config)
}

impl SocialHub {
    pub(crate) fn from_env() -> Arc<Self> {
        Self::from_config(config_from(
            |name| std::env::var_os(name),
            cfg!(debug_assertions),
        ))
    }

    fn from_config(config: Result<SocialConfig, String>) -> Arc<Self> {
        #[cfg(windows)]
        let init = config.map(|config| Ready {
            store: IdentityStore::windows(config.data_dir.clone()),
            config,
        });
        #[cfg(not(windows))]
        let init = config.and_then(|_| {
            Err(SocialError::new(
                ErrorCode::ProtectFailed,
                "Identity storage requires Windows.",
            )
            .to_string())
        });
        Arc::new(Self {
            init,
            service: Mutex::new(None),
            identity_mutation: Mutex::new(()),
            app: StdMutex::new(None),
            auth_url: StdMutex::new(None),
        })
    }

    pub(crate) fn set_app(&self, app: tauri::AppHandle) {
        *self.app.lock().unwrap() = Some(app);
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

    fn ready(&self) -> Result<&Ready, String> {
        self.init.as_ref().map_err(Clone::clone)
    }

    async fn store_job<T: Send + 'static>(
        self: &Arc<Self>,
        job: impl FnOnce(&IdentityStore) -> nosblox_social::Result<T> + Send + 'static,
    ) -> Result<T, String> {
        self.ready()?;
        let hub = Arc::clone(self);
        tauri::async_runtime::spawn_blocking(move || {
            job(&hub.ready()?.store).map_err(|e| e.to_string())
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

    // The caller holds identity_mutation, including during startup and shutdown.
    async fn start_stored(self: &Arc<Self>) -> Result<Option<Arc<SocialService>>, String> {
        let Some(identity) = self.store_job(IdentityStore::load).await? else {
            return Ok(None);
        };
        let service = Arc::new(
            SocialService::start_with(
                self.ready()?.config.clone(),
                identity,
                Some(self.auth_sink()),
            )
            .await
            .map_err(|e| e.to_string())?,
        );
        *self.service.lock().await = Some(Arc::clone(&service));
        Ok(Some(service))
    }

    async fn optional_service(self: &Arc<Self>) -> Result<Option<Arc<SocialService>>, String> {
        let _mutation = self.identity_mutation.lock().await;
        let current = self.service.lock().await.clone();
        match current {
            Some(service) => Ok(Some(service)),
            None => self.start_stored().await,
        }
    }

    async fn service(self: &Arc<Self>) -> Result<Arc<SocialService>, String> {
        self.optional_service().await?.ok_or_else(|| {
            SocialError::new(
                ErrorCode::IdentityMissing,
                "Create or import an identity first.",
            )
            .to_string()
        })
    }

    async fn stop_service(&self) {
        let old = self.service.lock().await.take();
        if let Some(service) = old {
            service.shutdown().await;
        }
    }

    async fn change_identity(
        self: &Arc<Self>,
        job: impl FnOnce(&IdentityStore) -> nosblox_social::Result<IdentitySummary> + Send + 'static,
    ) -> Result<IdentitySummary, String> {
        let _mutation = self.identity_mutation.lock().await;
        let summary = self.store_job(job).await?;
        self.stop_service().await;
        self.start_stored().await?;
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
        let _mutation = self.identity_mutation.lock().await;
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
        self.start_stored().await?;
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
        let _mutation = self.identity_mutation.lock().await;
        self.ready()?;
        self.stop_service().await;
        self.store_job(IdentityStore::remove).await
    }

    async fn social_get(self: &Arc<Self>) -> Result<Option<SocialSnapshot>, String> {
        match self.optional_service().await? {
            Some(service) => Ok(Some(service.snapshot().await)),
            None => Ok(None),
        }
    }

    async fn social_sync(self: &Arc<Self>) -> Result<SyncReport, String> {
        self.service()
            .await?
            .sync()
            .await
            .map_err(|e| e.to_string())
    }

    async fn social_follow(
        self: &Arc<Self>,
        target: String,
        petname: Option<String>,
    ) -> Result<PublishReport, String> {
        self.service()
            .await?
            .follow(&target, petname)
            .await
            .map_err(|e| e.to_string())
    }

    async fn social_unfollow(self: &Arc<Self>, pubkey: String) -> Result<PublishReport, String> {
        self.service()
            .await?
            .unfollow(&pubkey)
            .await
            .map_err(|e| e.to_string())
    }

    async fn social_profile_update(
        self: &Arc<Self>,
        edit: ProfileEdit,
    ) -> Result<PublishReport, String> {
        self.service()
            .await?
            .update_profile(edit)
            .await
            .map_err(|e| e.to_string())
    }

    async fn social_relays_set(
        self: &Arc<Self>,
        relays: Vec<RelayEntry>,
    ) -> Result<PublishReport, String> {
        self.service()
            .await?
            .set_relays(relays)
            .await
            .map_err(|e| e.to_string())
    }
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
) -> Result<PublishReport, String> {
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
