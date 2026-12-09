//! Typed invite IPC. Package facts come from the CLI; connectivity sees no keys.
use crate::{
    bridge,
    ports::{self, JoinRequest, PortInstall, Ports, PORT_PACKAGE},
    social::SocialHub,
};
use nosblox_social::diag::LockWait;
use nosblox_social::signal::{
    compat, new_id, Compat, HostedInvite, HostedInviteState, InstalledPackage, InviteBook, Join,
    ReceivedInvite, ReceivedInviteState, SessionDescriptor, SignalService, MAX_INVITE_TTL_SECS,
};
use nosblox_social::zap::TipRecipient;
use nosblox_social::{IdentityKind, InboxReport, SendReport};
use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    net::SocketAddr,
    pin::Pin,
    sync::{atomic::Ordering, Arc},
    time::{Duration, Instant},
};
use tauri::ipc::{InvokeBody, InvokeResponseBody, IpcResponse};

pub(crate) type Lookup<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// Small seam for fixture package facts, without a CLI or real game installation.
pub(crate) trait PackageLookup: Send + Sync {
    fn package<'a>(&'a self, id: &'a str) -> Lookup<'a, InstalledPackage>;
    fn installed<'a>(&'a self, id: &'a str) -> Lookup<'a, Option<InstalledPackage>>;
    /// This PC's BO2Rust for the port check (SD7): None unless built, approved and
    /// imported complete.
    fn port_install(&self) -> Lookup<'_, Option<PortInstall>> {
        Box::pin(async { Ok(None) })
    }
    /// The running lobby host's `port-lobby` join from `port-invite`; None while no
    /// lobby host runs. Only the backend ever holds it (SD8).
    fn port_lobby(&self) -> Lookup<'_, Option<Join>> {
        Box::pin(async { Ok(None) })
    }
    /// A package's tip recipients, read and checked by the backend and never
    /// supplied by the window (verification-and-tips.md 3.12). An empty list means
    /// the manifest lists no one. A lookup without a catalog can tip no package.
    fn tip_recipients<'a>(&'a self, _id: &'a str) -> Lookup<'a, Vec<TipRecipient>> {
        Box::pin(async { Err(crate::zap::target_refused()) })
    }
}

/// Runs a blocking CLI task with a port bridge, off the async runtime.
pub(crate) async fn with_ports<T: Send + 'static>(
    ports: Result<Ports, String>,
    task: impl FnOnce(&Ports) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let ports = ports?;
    tauri::async_runtime::spawn_blocking(move || task(&ports))
        .await
        .map_err(ipc_error)?
}

/// The CLI transport runs on Windows and macOS (the BO2Rust port, macos.md), and
/// only when the CLI exists. Without it a Mac saw every friend's lobby as
/// "Install required" and never sent join details while hosting.
fn cli_available() -> Result<bool, String> {
    Ok(cli_transport(&bridge::CliBridge::locate()?.binary))
}

/// [`cli_available`] for the CLI at `binary`: this OS has the transport and the CLI
/// is a file there.
fn cli_transport(binary: &std::path::Path) -> bool {
    cfg!(any(windows, target_os = "macos")) && binary.is_file()
}

fn json_value(text: &str) -> Result<InvokeBody, String> {
    Ok(InvokeBody::Json(
        InvokeResponseBody::Json(text.into())
            .deserialize()
            .map_err(ipc_error)?,
    ))
}

/// A package id and version from `catalog <id>` JSON, plus its pinned artifact hash.
pub(crate) fn catalog_package(id: &str, manifest: &str) -> Result<InstalledPackage, String> {
    let InvokeBody::Json(value) = json_value(manifest)? else {
        return Err("INTERNAL: Package details could not be read.".into());
    };
    let package_id = value["id"]
        .as_str()
        .filter(|value| *value == id)
        .ok_or_else(|| "SIGNAL_INVALID: The package id does not match.".to_string())?;
    let version = value["version"]
        .as_str()
        .filter(|value| !value.is_empty() && *value != "UNRESOLVED")
        .ok_or_else(|| "SIGNAL_INVALID: The package version is unavailable.".to_string())?;
    let sha256 = value["artifacts"]
        .as_array()
        .and_then(|artifacts| {
            artifacts
                .iter()
                .find(|artifact| artifact["id"].as_str() == Some(id))
        })
        .and_then(|artifact| artifact["sha256"].as_str())
        .map(str::to_owned);
    Ok(InstalledPackage {
        package_id: package_id.into(),
        version: version.into(),
        sha256,
    })
}

pub(crate) struct CliPackages;
impl CliPackages {
    /// [`PackageLookup::installed`] once it is known whether the CLI transport runs
    /// here (`available`, from [`cli_available`]).
    async fn installed_if(
        &self,
        available: bool,
        id: &str,
    ) -> Result<Option<InstalledPackage>, String> {
        // Without the CLI transport (another OS, or no CLI) nothing reads as
        // installed. This is not an install.
        if !available {
            return Ok(None);
        }
        if id == PORT_PACKAGE {
            return Ok(self.port_install().await?.map(|port| port.package));
        }
        Self::installed_status(id, bridge::status().await?.body().map_err(ipc_error)?)
    }
    fn installed_status(
        id: &str,
        body: InvokeResponseBody,
    ) -> Result<Option<InstalledPackage>, String> {
        let InvokeBody::Json(value) = InvokeBody::Json(body.deserialize().map_err(ipc_error)?)
        else {
            return Err("INTERNAL: Installed packages could not be read.".into());
        };
        let entries = value
            .as_array()
            .ok_or_else(|| "INTERNAL: Invalid package status.".to_string())?;
        let Some(entry) = entries.iter().find(|entry| {
            // RV3: a deployment whose game is gone is not a game you can play together.
            entry["package"].as_str() == Some(id)
                && entry["state"].as_str() == Some("deployed")
                && entry["game_missing"].as_bool() != Some(true)
        }) else {
            return Ok(None);
        };
        let version = entry["version"]
            .as_str()
            .ok_or_else(|| "INTERNAL: The installed version is unavailable.".to_string())?;
        // Both facts describe the ledger, even after the catalog changes.
        Ok(Some(InstalledPackage {
            package_id: id.into(),
            version: version.into(),
            sha256: entry["package_sha256"].as_str().map(str::to_owned),
        }))
    }
}

fn body_text(body: InvokeResponseBody) -> Result<String, String> {
    match body {
        InvokeResponseBody::Json(text) => Ok(text),
        InvokeResponseBody::Raw(_) => Err(ipc_error("JSON required")),
    }
}

impl PackageLookup for CliPackages {
    fn package<'a>(&'a self, id: &'a str) -> Lookup<'a, InstalledPackage> {
        Box::pin(async move {
            if id == PORT_PACKAGE {
                // The port's own admission (`catalog bo2rust`); SkyCraft's stays as is.
                let manifest = with_ports(Ports::locate(), |ports| ports.manifest(PORT_PACKAGE));
                return catalog_package(id, &manifest.await?);
            }
            // Exactly the existing package_get bridge path and package admission.
            let body = bridge::package_get(id.to_owned())
                .await?
                .body()
                .map_err(ipc_error)?;
            catalog_package(id, &body_text(body)?)
        })
    }

    fn installed<'a>(&'a self, id: &'a str) -> Lookup<'a, Option<InstalledPackage>> {
        Box::pin(async move { self.installed_if(cli_available()?, id).await })
    }

    fn port_install(&self) -> Lookup<'_, Option<PortInstall>> {
        Box::pin(async {
            if !cli_available()? {
                return Ok(None);
            }
            with_ports(Ports::locate(), Ports::install).await
        })
    }

    fn port_lobby(&self) -> Lookup<'_, Option<Join>> {
        Box::pin(async {
            if !cli_available()? {
                return Ok(None);
            }
            with_ports(Ports::locate(), Ports::lobby).await
        })
    }

    /// `catalog_tip_recipients` on the located CLI. Any failure to reach the CLI is
    /// the fixed `ZAP_RECIPIENTS_INVALID` too: only a fixed refusal leaves this
    /// function.
    fn tip_recipients<'a>(&'a self, id: &'a str) -> Lookup<'a, Vec<TipRecipient>> {
        Box::pin(async move {
            let known = crate::zap::TIP_PACKAGES
                .into_iter()
                .find(|known| *known == id);
            let Some(id) = known else {
                return Err(crate::zap::target_refused());
            };
            with_ports(Ports::locate(), move |ports| {
                catalog_tip_recipients(ports, id)
            })
            .await
            .map_err(crate::zap::lookup_error)
        })
    }
}

/// One tip package's recipients as the catalog lists them: `catalog <id>` through
/// `ports`' bridge (the arguments of `Ports::manifest` for BO2Rust and of
/// `package_get` for SkyCraft), bounded like a status read. The whole manifest text
/// is read, so `tipRecipients` is not projected away, and
/// `crate::zap::tip_recipients` checks it (the CLI's `catalog` output is not
/// validated). A CLI error can hold paths: only a fixed refusal leaves this function.
pub(crate) fn catalog_tip_recipients(ports: &Ports, id: &str) -> Result<Vec<TipRecipient>, String> {
    let manifest = if id == PORT_PACKAGE {
        ports.manifest(PORT_PACKAGE)
    } else if id == "skycraft" {
        bridge::package_args("catalog", id.to_owned())
            .and_then(|args| ports.bridge.run_bounded(args, Some(ports.bounds.status)))
    } else {
        return Err(crate::zap::target_refused());
    };
    let manifest = manifest.map_err(|_| crate::zap::recipients_invalid())?;
    crate::zap::tip_recipients(id, &manifest)
}

fn ipc_error(_: impl std::fmt::Display) -> String {
    "INTERNAL: Desktop signaling data could not be encoded or read.".into()
}

// Use Tauri's existing serde serializer for crate types and JSON values. No new
// external dependency or handwritten JSON escaping is needed in this workspace.
fn fields(
    base: impl IpcResponse,
    extra: Vec<(&str, InvokeResponseBody)>,
) -> tauri::Result<InvokeResponseBody> {
    let InvokeBody::Json(mut value) = InvokeBody::Json(base.body()?.deserialize()?) else {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "JSON required").into());
    };
    for (name, field) in extra {
        value[name] = field.deserialize()?;
    }
    value.body()
}

#[derive(Debug)]
pub(crate) struct HostedView(pub HostedInvite);
impl IpcResponse for HostedView {
    fn body(self) -> tauri::Result<InvokeResponseBody> {
        let npub = nosblox_social::npub(&self.0.invitee);
        fields(self.0, vec![("inviteeNpub", npub.body()?)])
    }
}

#[derive(Debug)]
pub(crate) struct ReceivedView {
    pub invite: ReceivedInvite,
    pub compat: Option<Compat>,
}
impl IpcResponse for ReceivedView {
    fn body(self) -> tauri::Result<InvokeResponseBody> {
        let npub = nosblox_social::npub(&self.invite.host);
        let body = fields(
            self.invite,
            vec![("hostNpub", npub.body()?), ("compat", self.compat.body()?)],
        )?;
        lobby_view(body)
    }
}

/// D8 / S4.1: the window sees a `port-lobby` join only as `{kind, host, port}`. Its
/// code, protocol, rev and digest stay in the backend.
fn lobby_view(body: InvokeResponseBody) -> tauri::Result<InvokeResponseBody> {
    let InvokeBody::Json(mut value) = InvokeBody::Json(body.deserialize()?) else {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "JSON required").into());
    };
    if let Some(join) = value.pointer_mut("/state/descriptor/join") {
        if join["kind"] == "port-lobby" {
            let InvokeBody::Json(mut shown) = InvokeBody::Json(
                InvokeResponseBody::Json(r#"{"kind":"port-lobby","host":null,"port":null}"#.into())
                    .deserialize()?,
            ) else {
                return Err(
                    std::io::Error::new(std::io::ErrorKind::InvalidData, "JSON required").into(),
                );
            };
            shown["host"] = join["host"].take();
            shown["port"] = join["port"].take();
            *join = shown;
        }
    }
    value.body()
}

#[derive(Debug, Default)]
pub(crate) struct InviteLists {
    pub hosted: Vec<HostedView>,
    pub received: Vec<ReceivedView>,
}
impl IpcResponse for InviteLists {
    fn body(self) -> tauri::Result<InvokeResponseBody> {
        // Deserialize only serializer output, to assemble the two typed arrays.
        let InvokeBody::Json(mut value) = InvokeBody::Json(
            InvokeResponseBody::Json("{\"hosted\":[],\"received\":[]}".into()).deserialize()?,
        ) else {
            return Err(
                std::io::Error::new(std::io::ErrorKind::InvalidData, "JSON required").into(),
            );
        };
        for entry in self.hosted {
            if let Some(array) = value["hosted"].as_array_mut() {
                array.push(entry.body()?.deserialize()?);
            }
        }
        for entry in self.received {
            if let Some(array) = value["received"].as_array_mut() {
                array.push(entry.body()?.deserialize()?);
            }
        }
        value.body()
    }
}

pub(crate) struct InviteSyncReport {
    pub inbox: Option<InboxReport>,
    pub invites: InviteLists,
}
impl IpcResponse for InviteSyncReport {
    fn body(self) -> tauri::Result<InvokeResponseBody> {
        let summary = match self.inbox {
            Some(inbox) => inbox.body()?,
            None => InvokeResponseBody::Json("{\"accepted\":0,\"rejected\":{},\"flowApplied\":0,\"flowRefused\":{},\"answered\":[],\"failed\":[],\"relays\":[],\"truncated\":false}".into()),
        };
        fields(self.invites, vec![("summary", summary)])
    }
}

pub(crate) struct SentInvite<T> {
    pub invite: T,
    pub delivery: SendReport,
}
impl<T: IpcResponse> IpcResponse for SentInvite<T> {
    fn body(self) -> tauri::Result<InvokeResponseBody> {
        fields(
            InvokeResponseBody::Json("{}".into()),
            vec![
                ("invite", self.invite.body()?),
                ("delivery", self.delivery.body()?),
            ],
        )
    }
}

/// A pinned descriptor hash needs a pinned ledger hash; an unknown one is unproven.
fn ledger_compat(descriptor: &SessionDescriptor, installed: Option<&InstalledPackage>) -> Compat {
    match compat(descriptor, installed) {
        Compat::Ready
            if descriptor.package_sha256.is_some()
                && installed.is_some_and(|package| package.sha256.is_none()) =>
        {
            Compat::HashMismatch
        }
        result => result,
    }
}

fn install_required() -> String {
    "INSTALL_REQUIRED: Install or update this game on this PC to the invited version first.".into()
}

/// The port lock the desktop checks (SD7, P4.7) when invites are shown and before a
/// join: package and version (M3 S3.4), then runtime rev and prepared digest,
/// exactly. The CLI checks rev and digest again at launch, plus verify and protocol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PortCheck {
    Ready,
    /// Not built, approved and imported, another package, or another version.
    Install(Compat),
    Rev {
        local: String,
        host: String,
    },
    Prepared,
}

fn short_rev(rev: &str) -> String {
    rev.chars().take(8).collect()
}

pub(crate) fn port_check(
    descriptor: &SessionDescriptor,
    install: Option<&PortInstall>,
) -> PortCheck {
    let Join::PortLobby { rev, prepared, .. } = &descriptor.join else {
        return PortCheck::Install(Compat::InstallRequired);
    };
    match compat(descriptor, install.map(|install| &install.package)) {
        Compat::Ready => {}
        other => return PortCheck::Install(other),
    }
    let Some(install) = install else {
        return PortCheck::Install(Compat::InstallRequired);
    };
    if install.rev != *rev {
        return PortCheck::Rev {
            local: install.rev.clone(),
            host: rev.clone(),
        };
    }
    if install.digest != *prepared {
        return PortCheck::Prepared;
    }
    PortCheck::Ready
}

impl PortCheck {
    /// The invite list's `compat`: a rev difference is an update with short revs, a
    /// digest difference a hash mismatch.
    pub(crate) fn compat(&self) -> Compat {
        match self {
            Self::Ready => Compat::Ready,
            Self::Install(compat) => compat.clone(),
            Self::Rev { local, host } => Compat::UpdateRequired {
                installed: short_rev(local),
                wanted: short_rev(host),
            },
            Self::Prepared => Compat::HashMismatch,
        }
    }
    /// `port_join` refuses anything but Ready, with the codes `api/ports.ts` knows.
    pub(crate) fn ready(&self) -> Result<(), String> {
        match self {
            Self::Ready => Ok(()),
            Self::Install(_) => Err(install_required()),
            Self::Rev { local, host } => Err(format!(
                "REV_MISMATCH: Your friend runs BO2Rust {}; you have {}. Use the same BO2Rust version.",
                short_rev(host),
                short_rev(local)
            )),
            Self::Prepared => Err("PREPARED_MISMATCH: Your prepared BO2Rust folder differs from your friend's. Import the same folder.".into()),
        }
    }
}

/// Ledger facts for one command: at most one CLI status run per package id, and
/// one port lookup. A failed lookup is kept as unknown, so it is not retried
/// within the call.
#[derive(Default)]
struct LedgerCache {
    packages: BTreeMap<String, Option<Option<InstalledPackage>>>,
    port: Option<Option<Option<PortInstall>>>,
}

impl SocialHub {
    async fn ledger(&self, cache: &mut LedgerCache, id: &str) -> Option<Option<InstalledPackage>> {
        if let Some(known) = cache.packages.get(id) {
            return known.clone();
        }
        let installed = self.packages.installed(id).await.ok();
        cache.packages.insert(id.to_owned(), installed.clone());
        installed
    }

    async fn port_facts(&self, cache: &mut LedgerCache) -> Option<Option<PortInstall>> {
        if let Some(known) = &cache.port {
            return known.clone();
        }
        let install = self.packages.port_install().await.ok();
        cache.port = Some(install.clone());
        install
    }

    /// Never fails: a failed lookup reads as unknown compatibility (null), so it
    /// cannot hide other invites or report failure after a committed change.
    /// An ended Joined is history and the UI shows no compatibility for it: no
    /// lookup. A live Joined BO2Rust lobby can be joined again (SL2 rule 3), so it
    /// gets the port check as a Joinable one does.
    async fn received_view_with(
        &self,
        invite: ReceivedInvite,
        cache: &mut LedgerCache,
    ) -> ReceivedView {
        let now = nosblox_social::util::unix_now();
        let compatibility = match &invite.state {
            ReceivedInviteState::Joined { descriptor, .. }
                if invite.joined_live(now) && matches!(descriptor.join, Join::PortLobby { .. }) =>
            {
                self.port_facts(cache)
                    .await
                    .map(|install| port_check(descriptor, install.as_ref()).compat())
            }
            ReceivedInviteState::Joinable { descriptor, .. }
                if matches!(descriptor.join, Join::PortLobby { .. }) =>
            {
                self.port_facts(cache)
                    .await
                    .map(|install| port_check(descriptor, install.as_ref()).compat())
            }
            ReceivedInviteState::Joinable { descriptor, .. } => self
                .ledger(cache, &descriptor.package_id)
                .await
                .map(|installed| ledger_compat(descriptor, installed.as_ref())),
            _ => None,
        };
        ReceivedView {
            invite,
            compat: compatibility,
        }
    }

    async fn received_view(&self, invite: ReceivedInvite) -> ReceivedView {
        self.received_view_with(invite, &mut LedgerCache::default())
            .await
    }

    async fn invite_lists(&self, mut book: InviteBook) -> InviteLists {
        let started = Instant::now();
        // Cached reads also honor wall-clock expiry, without an inbox sync or disk write.
        book.expire(nosblox_social::util::unix_now());
        let mut cache = LedgerCache::default();
        // A superseded lobby is gone: no port check for it (each is a CLI read) and no
        // "Update required" for a lobby its host already replaced.
        let superseded = superseded_port_invites(&book.received);
        let mut received = vec![];
        for invite in book.received {
            received.push(if superseded.contains(&invite.invite_id) {
                ReceivedView {
                    invite,
                    compat: None,
                }
            } else {
                self.received_view_with(invite, &mut cache).await
            });
        }
        let elapsed = started.elapsed();
        if elapsed >= Duration::from_millis(50) {
            nosblox_diag::debug(
                "invite.list",
                None,
                nosblox_diag::fields!({
                    "invite_lists_ms": elapsed.as_millis() as u64,
                    "port_facts": cache.port.is_some(),
                }),
            );
        }
        InviteLists {
            hosted: book.hosted.into_iter().map(HostedView).collect(),
            received,
        }
    }

    pub(crate) async fn invites_get(self: &Arc<Self>) -> Result<InviteLists, String> {
        let (_operation, _) = self.lock_identity("invites_get", None).await;
        Ok(self
            .invite_lists(self.signal_locked().await?.invites())
            .await)
    }

    pub(crate) async fn signal_reset_clock_floor(
        self: &Arc<Self>,
        confirmed: Option<bool>,
    ) -> Result<(), String> {
        if confirmed != Some(true) {
            return Err("SIGNAL_FLOW: Confirm the signaling clock reset first.".into());
        }
        let mut operation = self.identity_mutation.try_lock().map_err(|_| {
            "SIGNAL_FLOW: Signaling is busy. Try resetting its clock again when it finishes."
                .to_string()
        })?;
        *operation = Some("signal_reset_clock_floor");
        self.signal_locked()
            .await?
            .reset_clock_floor()
            .map_err(|e| e.to_string())
    }

    /// Tests call this (the Sync button's full scan); the command uses
    /// [`Self::invites_sync_sent`].
    #[cfg(test)]
    pub(crate) async fn invites_sync(self: &Arc<Self>) -> Result<InviteSyncReport, String> {
        self.invites_sync_sent(true).await.map(|(report, _)| report)
    }

    /// [`Self::invites_sync`], with the BO2Rust invites whose join details it sent.
    ///
    /// Relay budget (2026-11-30): a background poll (`manual` false) is
    /// `check_inbox`, which asks the relays only when the live subscription saw
    /// a new message, when it is not live, or every 5 minutes. The Sync button
    /// (`manual`) scans now and, while a relay answers `rate-limited:`, tries
    /// again at about 2, 5 and 9 s, releasing every lock between tries.
    pub(crate) async fn invites_sync_sent(
        self: &Arc<Self>,
        manual: bool,
    ) -> Result<(InviteSyncReport, Vec<String>), String> {
        let mut pauses = if manual {
            MANUAL_SYNC_PAUSES.iter()
        } else {
            [].iter()
        };
        loop {
            let result = self.invites_sync_once(manual).await;
            if let Err(error) = &result {
                if error.starts_with("RELAY_RATE_LIMITED:") {
                    if let Some(pause) = pauses.next() {
                        let pause = nosblox_social::util::jitter(*pause, 20);
                        let _ =
                            tauri::async_runtime::spawn_blocking(move || std::thread::sleep(pause))
                                .await;
                        continue;
                    }
                }
            }
            return result;
        }
    }

    async fn invites_sync_once(
        self: &Arc<Self>,
        manual: bool,
    ) -> Result<(InviteSyncReport, Vec<String>), String> {
        let (_operation, lock_wait) = self.lock_identity("invites_sync_once", None).await;
        let kind = self.invite_identity_locked().await?;
        let signal = self.signal_locked().await?;
        // Watch identities cannot decrypt. Listing/sync still work without pretending
        // a relay answered, or claiming receipt of any encrypted message.
        let mut sent = vec![];
        let inbox = if kind == IdentityKind::ReadOnly {
            None
        } else {
            let inbox = if manual {
                signal.sync_inbox_with("manual", None).await
            } else {
                signal.check_inbox_with("check", None).await
            }
            .map_err(|e| e.to_string())?;
            // SD10: an accept that just arrived meets a running lobby host.
            sent = self.send_port_sessions_with(&signal, lock_wait).await;
            Some(inbox)
        };
        Ok((
            InviteSyncReport {
                inbox,
                invites: self.invite_lists(signal.invites()).await,
            },
            sent,
        ))
    }

    pub(crate) async fn invite_send(
        self: &Arc<Self>,
        friend: String,
        package_id: String,
        note: Option<String>,
    ) -> Result<SentInvite<HostedView>, String> {
        let (_operation, _) = self.lock_identity("invite_send", None).await;
        self.writable_locked().await?;
        if friend.len() != 64
            || !friend
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err("INVALID_KEY: Choose a contact's hexadecimal public key.".into());
        }
        let friend = nosblox_social::parse_public_key(&friend).map_err(|e| e.to_string())?;
        if !self
            .service_locked()
            .await?
            .snapshot()
            .await
            .contacts
            .iter()
            .any(|contact| contact.pubkey == friend.to_hex())
        {
            return Err(
                "SIGNAL_NOT_CONTACT: The recipient is not on your current follow list.".into(),
            );
        }
        // The catalog lookup admits the package id; the invite carries the host's
        // own ledger facts, which is what the host actually runs.
        self.packages.package(&package_id).await?;
        let package = self
            .packages
            .installed(&package_id)
            .await?
            .ok_or_else(install_required)?;
        let (invite, delivery) = self
            .signal_locked()
            .await?
            .invite(
                &friend,
                package.package_id,
                package.version,
                package.sha256,
                note,
                MAX_INVITE_TTL_SECS,
            )
            .await
            .map_err(|e| e.to_string())?;
        Ok(SentInvite {
            invite: HostedView(invite),
            delivery,
        })
    }

    pub(crate) async fn invite_respond(
        self: &Arc<Self>,
        invite_id: String,
        accept: bool,
    ) -> Result<SentInvite<ReceivedView>, String> {
        let (_operation, _) = self.lock_identity("invite_respond", None).await;
        self.writable_locked().await?;
        let (invite, delivery) = self
            .signal_locked()
            .await?
            .respond(&invite_id, accept)
            .await
            .map_err(|e| e.to_string())?;
        Ok(SentInvite {
            invite: self.received_view(invite).await,
            delivery,
        })
    }

    pub(crate) async fn invite_send_session(
        self: &Arc<Self>,
        invite_id: String,
        join: Join,
    ) -> Result<SentInvite<HostedView>, String> {
        let (_operation, _) = self.lock_identity("invite_send_session", None).await;
        self.writable_locked().await?;
        let signal = self.signal_locked().await?;
        let book = signal.invites();
        let entry = book
            .hosted
            .iter()
            .find(|entry| entry.invite_id == invite_id)
            .ok_or_else(|| "SIGNAL_FLOW: This hosted invite does not exist.".to_string())?;
        let descriptor = hosted_descriptor(entry, join)?;
        // Join details only for the version the host has deployed right now.
        let installed = self.packages.installed(&descriptor.package_id).await?;
        if ledger_compat(&descriptor, installed.as_ref()) != Compat::Ready {
            return Err(install_required());
        }
        let (invite, delivery) = signal
            .send_session(&invite_id, descriptor)
            .await
            .map_err(|e| e.to_string())?;
        Ok(SentInvite {
            invite: HostedView(invite),
            delivery,
        })
    }

    pub(crate) async fn invite_revoke(
        self: &Arc<Self>,
        invite_id: String,
    ) -> Result<SentInvite<HostedView>, String> {
        let (_operation, _) = self.lock_identity("invite_revoke", None).await;
        self.writable_locked().await?;
        let (invite, delivery) = self
            .signal_locked()
            .await?
            .revoke(&invite_id, None)
            .await
            .map_err(|e| e.to_string())?;
        Ok(SentInvite {
            invite: HostedView(invite),
            delivery,
        })
    }

    pub(crate) async fn invite_mark_joined(
        self: &Arc<Self>,
        invite_id: String,
    ) -> Result<ReceivedView, String> {
        let (_operation, _) = self.lock_identity("invite_mark_joined", None).await;
        self.writable_locked().await?;
        let invite = self
            .signal_locked()
            .await?
            .mark_joined(&invite_id)
            .await
            .map_err(|e| e.to_string())?;
        Ok(self.received_view(invite).await)
    }

    pub(crate) async fn connect_probe(
        self: &Arc<Self>,
        host: String,
        port: u16,
    ) -> Result<ProbeResult, String> {
        // Hold the hub lock through the probe: unfollow, revoke sync, removal and
        // other probes cannot race admission or fan out concurrent scans.
        let (_operation, _) = self.lock_identity("connect_probe", None).await;
        let addr = permitted_probe(self.signal_locked().await?.invites(), &host, port)?;
        tauri::async_runtime::spawn_blocking(move || {
            ProbeResult(nosblox_connect::probe_tcp(addr, Duration::from_secs(3)))
        })
        .await
        .map_err(|_| "INTERNAL: The address check could not finish.".into())
    }

    /// SD10: when an accepted BO2Rust invite meets a running lobby host, the backend
    /// sends that lobby's join details itself, built only from `port-invite` output.
    /// The flow moves each invite to sessionSent, so it is sent once. Returns the
    /// invites whose join details went out; any failure leaves an invite accepted for
    /// the next try.
    pub(crate) async fn send_port_sessions(self: &Arc<Self>) -> Vec<String> {
        let (_operation, lock_wait) = self.lock_identity("send_port_sessions", None).await;
        if self.writable_locked().await.is_err() {
            return vec![];
        }
        match self.signal_locked().await {
            Ok(signal) => self.send_port_sessions_with(&signal, lock_wait).await,
            Err(_) => vec![],
        }
    }

    /// The caller holds identity_mutation and has a writable identity.
    async fn send_port_sessions_with(
        &self,
        signal: &SignalService,
        lock_wait: LockWait,
    ) -> Vec<String> {
        let mut book = signal.invites();
        book.expire(nosblox_social::util::unix_now());
        let due: Vec<HostedInvite> = book
            .hosted
            .into_iter()
            .filter(|entry| {
                entry.package_id == PORT_PACKAGE && entry.state == HostedInviteState::Accepted
            })
            .collect();
        if due.is_empty() {
            return vec![];
        }
        // No lobby host (SESSION_NOT_RUNNING), its window in a friend's lobby (LOBBY_AWAY,
        // SD13: the invite stays accepted and gets its details once the window is back
        // home) or unreadable details: nothing is sent.
        let started = Instant::now();
        let lobby = self.packages.port_lobby().await;
        let lobby_ms = started.elapsed().as_millis() as u64;
        let join = match lobby {
            Ok(Some(join)) => join,
            other => {
                let reason = match &other {
                    Ok(_) => "no-lobby".to_owned(),
                    Err(error) => crate::diag::code_of(error).to_owned(),
                };
                for entry in &due {
                    details_waiting(entry, &reason, lobby_ms, None);
                }
                return vec![];
            }
        };
        // Join details only for the version this PC runs now (as invite_send_session).
        let started = Instant::now();
        let installed = self.packages.installed(PORT_PACKAGE).await;
        let installed_ms = started.elapsed().as_millis() as u64;
        let Ok(Some(installed)) = installed else {
            for entry in &due {
                details_waiting(entry, "INSTALL_REQUIRED", lobby_ms, Some(installed_ms));
            }
            return vec![];
        };
        let mut sent = vec![];
        for entry in due {
            if entry.package_version != installed.version {
                details_waiting(&entry, "VERSION_MISMATCH", lobby_ms, Some(installed_ms));
                continue;
            }
            let descriptor = match port_descriptor(&entry, join.clone()) {
                Ok(descriptor) => descriptor,
                Err(error) => {
                    details_waiting(
                        &entry,
                        crate::diag::code_of(&error),
                        lobby_ms,
                        Some(installed_ms),
                    );
                    continue;
                }
            };
            details_generated(&entry, &descriptor, lock_wait, lobby_ms, installed_ms);
            let started = std::time::Instant::now();
            let result = signal.send_session(&entry.invite_id, descriptor).await;
            nosblox_diag::record(
                if result.is_ok() {
                    nosblox_diag::Level::Info
                } else {
                    nosblox_diag::Level::Warn
                },
                // The error's code only: its text could quote the descriptor it failed on.
                "details.send",
                Some(&entry.invite_id),
                None,
                nosblox_diag::fields!({
                    "to": nosblox_diag::key(&entry.invitee.to_hex()),
                    "ok": result.is_ok(),
                    "code": result.as_ref().err().map(|error| crate::diag::code_of(&error.to_string()).to_owned()),
                    "ms": started.elapsed().as_millis() as u64,
                }),
            );
            if result.is_ok() {
                sent.push(entry.invite_id);
            }
        }
        sent
    }

    /// JF7: while this PC hosts a BO2Rust lobby, its watcher asks the relays for answers
    /// to the BO2Rust invites still waiting for one, so an accept gets its join details
    /// within one look rather than at the Invites panel's next 90 s check. Nothing is
    /// fetched while no BO2Rust invite waits. Returns the invites whose join details
    /// were sent.
    pub(crate) async fn sync_port_invites(self: &Arc<Self>) -> Vec<String> {
        let (_operation, lock_wait) = self.lock_identity("sync_port_invites", None).await;
        if self.writable_locked().await.is_err() {
            return vec![];
        }
        let Ok(signal) = self.signal_locked().await else {
            return vec![];
        };
        let mut book = signal.invites();
        book.expire(nosblox_social::util::unix_now());
        let waiting = book.hosted.iter().any(|entry| {
            entry.package_id == PORT_PACKAGE && entry.state == HostedInviteState::Invited
        });
        if waiting && signal.check_inbox_with("check", None).await.is_err() {
            return vec![];
        }
        self.send_port_sessions_with(&signal, lock_wait).await
    }

    /// One look for the join details of the invites this player accepted (LX5). Only
    /// an accepted invite that has not expired waits; with none, nothing is fetched.
    pub(crate) async fn look_for_details(self: &Arc<Self>) -> DetailsLook {
        let (_operation, _) = self.lock_identity("look_for_details", None).await;
        if self.writable_locked().await.is_err() {
            return DetailsLook::default();
        }
        let Ok(signal) = self.signal_locked().await else {
            return DetailsLook::default();
        };
        let before = awaiting_details(signal.invites());
        if before.is_empty() {
            return DetailsLook::default();
        }
        let error = signal
            .check_inbox_with("details-watch", None)
            .await
            .err()
            .map(|e| e.to_string());
        let book = signal.invites();
        for invite in book
            .received
            .iter()
            .filter(|invite| before.contains(&invite.invite_id))
        {
            details_outcome(invite);
        }
        let arrived = book
            .received
            .iter()
            .filter(|invite| {
                before.contains(&invite.invite_id)
                    && matches!(invite.state, ReceivedInviteState::Joinable { .. })
            })
            .map(|invite| (invite.invite_id.clone(), invite.package_id.clone()))
            .collect();
        let after = awaiting_details(book);
        DetailsLook {
            changed: after != before,
            waiting: !after.is_empty(),
            arrived,
            error,
        }
    }

    /// Whether an accepted, unexpired invite waits for join details (no relay call).
    /// LX9: the pause between details looks. It ends early when the live inbox
    /// wants a scan (a wrap arrived, or its relay is back after a drop), so the
    /// next look takes the join details at once rather than up to `pause` later.
    /// Holds no hub lock while it waits.
    pub(crate) async fn details_pause(self: &Arc<Self>, pause: Duration) {
        let signal = self.signal.lock().await.clone();
        match signal {
            Some(signal) => {
                signal.wait_inbox_wake(pause).await;
            }
            None => {
                let _ =
                    tauri::async_runtime::spawn_blocking(move || std::thread::sleep(pause)).await;
            }
        }
    }

    /// SD15: [`Self::details_pause`] that says whether the live inbox woke it (a scan is
    /// due now) rather than `pause` passing.
    pub(crate) async fn inbox_pause(self: &Arc<Self>, pause: Duration) -> bool {
        let signal = self.signal.lock().await.clone();
        match signal {
            Some(signal) => signal.wait_inbox_wake(pause).await,
            None => {
                let _ =
                    tauri::async_runtime::spawn_blocking(move || std::thread::sleep(pause)).await;
                false
            }
        }
    }

    /// SD15: one look for the BO2Rust invites the game window may offer. `check` asks
    /// the relays first (`check_inbox`: only when the live inbox saw something, when it
    /// is not live, or every 5 minutes). None when this identity cannot answer an
    /// invite (none, or watch only). Names are the friend's as the Invites page shows
    /// them, cleaned for the game ([`crate::ingame::friend_name`]).
    pub(crate) async fn ingame_look(self: &Arc<Self>, check: bool) -> Option<IngameLook> {
        let (_operation, _) = self.lock_identity("ingame_look", None).await;
        self.writable_locked().await.ok()?;
        let signal = self.signal_locked().await.ok()?;
        let error = if check {
            signal
                .check_inbox_with("ingame", None)
                .await
                .err()
                .map(|e| e.to_string())
        } else {
            None
        };
        let book = signal.invites();
        let codes = port_codes(&book);
        let candidates = ingame_candidates(book, nosblox_social::util::unix_now());
        let contacts = match self.service_locked().await {
            Ok(service) => service.snapshot().await.contacts,
            Err(_) => vec![],
        };
        let names = candidates
            .iter()
            .map(|candidate| {
                let contact = contacts.iter().find(|c| c.pubkey == candidate.host);
                crate::ingame::friend_name(contact, &codes)
            })
            .collect();
        Some(IngameLook {
            candidates,
            names,
            codes,
            error,
        })
    }

    /// SD15: where one received invite stands for an in-game Join.
    pub(crate) async fn ingame_stage(self: &Arc<Self>, invite_id: &str) -> IngameNow {
        let (_operation, _) = self.lock_identity("ingame_stage", Some(invite_id)).await;
        match self.signal_locked().await {
            Ok(signal) => ingame_now(
                signal.invites(),
                invite_id,
                nosblox_social::util::unix_now(),
            ),
            Err(_) => IngameNow::Gone("FAILED"),
        }
    }

    pub(crate) async fn awaits_details(self: &Arc<Self>) -> bool {
        match self.signal_locked().await {
            Ok(signal) => !awaiting_details(signal.invites()).is_empty(),
            Err(_) => false,
        }
    }

    /// SD10: hosting stopped, so this host's session-sent BO2Rust invites are
    /// revoked; the friend's invite then reads cancelled. Returns how many were
    /// revoked and how many are still marked sent (no relay accepted their revoke, or
    /// the identity cannot sign now): SL2 rule 7 retries those.
    pub(crate) async fn revoke_port_sessions(self: &Arc<Self>) -> RevokedPorts {
        let (_operation, _) = self.lock_identity("revoke_port_sessions", None).await;
        if self.writable_locked().await.is_err() {
            return RevokedPorts::default();
        }
        let Ok(signal) = self.signal_locked().await else {
            return RevokedPorts::default();
        };
        let mut book = signal.invites();
        book.expire(nosblox_social::util::unix_now());
        let (mut revoked, mut left) = (0, 0);
        for entry in book.hosted.iter().filter(|entry| {
            entry.package_id == PORT_PACKAGE && entry.state == HostedInviteState::SessionSent
        }) {
            if signal.revoke(&entry.invite_id, None).await.is_ok() {
                revoked += 1;
            } else {
                left += 1;
            }
        }
        RevokedPorts { revoked, left }
    }

    /// P4.6 `port_join`: the stdin request for one current, joinable BO2Rust lobby
    /// invite whose port check passes. Every refusal comes before any CLI call.
    pub(crate) async fn port_join_request(
        self: &Arc<Self>,
        invite_id: &str,
    ) -> Result<JoinRequest, String> {
        let (_operation, lock_wait) = self
            .lock_identity("port_join_request", Some(invite_id))
            .await;
        let started = Instant::now();
        self.writable_locked().await?;
        let signal = self.signal_locked().await?;
        let signal_ready_ms = started.elapsed().as_millis() as u64;
        // LX5: a revoke can still be on the relay (an app just started, its saved list
        // still joinable): fetch it first, so Join never opens a lobby that is gone.
        // Without an answer the saved state stands, as before.
        let started = Instant::now();
        let _ = signal.sync_inbox_with("before-join", None).await;
        let before_join_ms = started.elapsed().as_millis() as u64;
        let target = port_join_target(
            signal.invites(),
            invite_id,
            nosblox_social::util::unix_now(),
        );
        let descriptor = match target {
            Ok(descriptor) => descriptor,
            Err(error) => {
                nosblox_diag::warn(
                    "port.join",
                    Some(invite_id),
                    nosblox_diag::fields!({
                        "step": "target", "outcome": crate::diag::code_of(&error), "error": crate::diag::redact(&error),
                        "lock_wait_ms": lock_wait.ms, "prev_holder": lock_wait.previous,
                        "signal_ready_ms": signal_ready_ms, "before_join_ms": before_join_ms,
                    }),
                );
                return Err(error);
            }
        };
        let started = Instant::now();
        let install = self.packages.port_install().await?;
        let port_install_ms = started.elapsed().as_millis() as u64;
        let checked = port_check(&descriptor, install.as_ref()).ready();
        let (address, protocol, rev, prepared) = join_facts(&descriptor.join);
        nosblox_diag::record(
            if checked.is_ok() {
                nosblox_diag::Level::Info
            } else {
                nosblox_diag::Level::Warn
            },
            "port.join",
            Some(invite_id),
            None,
            nosblox_diag::fields!({
                "step": "check",
                "outcome": checked.as_ref().err().map_or("ready", |error| crate::diag::code_of(error)),
                "address": address,
                "protocol": protocol,
                "rev": rev,
                "prepared": prepared,
                "session": descriptor.session_id,
                "local_rev": install.as_ref().map(|install| install.rev.clone()),
                "lock_wait_ms": lock_wait.ms,
                "prev_holder": lock_wait.previous,
                "signal_ready_ms": signal_ready_ms,
                "before_join_ms": before_join_ms,
                "port_install_ms": port_install_ms,
            }),
        );
        checked?;
        ports::join_request_for(&descriptor.join, Some(invite_id))
    }
}

/// What [`SocialHub::look_for_details`] found.
#[derive(Debug, Default)]
pub(crate) struct DetailsLook {
    /// An accepted invite still waits for its join details.
    pub(crate) waiting: bool,
    /// The set of waiting invites changed (details arrived, revoked or expired).
    pub(crate) changed: bool,
    /// (invite, package) for each invite whose join details arrived in this look.
    pub(crate) arrived: Vec<(String, String)>,
    /// The relay check failed; the next look tries again.
    pub(crate) error: Option<String>,
}

/// The accepted, unexpired received invites: they wait for join details.
fn awaiting_details(mut book: InviteBook) -> Vec<String> {
    book.expire(nosblox_social::util::unix_now());
    book.received
        .into_iter()
        .filter(|invite| invite.state == ReceivedInviteState::Accepted)
        .map(|invite| invite.invite_id)
        .collect()
}

/// Pauses between the Sync button's tries while a relay answers `rate-limited:`
/// (about 2, 5 and 9 s after the first; Netstr frees requests every 10 s).
const MANUAL_SYNC_PAUSES: [Duration; 3] = [
    Duration::from_secs(2),
    Duration::from_secs(3),
    Duration::from_secs(4),
];

/// How often [`details_watch`] checks for awaited join details. Each look is
/// `check_inbox`: it asks the relays only when the live subscription saw a new
/// message (or is not live), so a short period costs no relay requests.
pub(crate) const DETAILS_EVERY: Duration = Duration::from_secs(5);
/// Looks at [`DETAILS_EVERY`] before the watch slows to six times that: the host
/// sends within seconds while hosting (JF7 watcher), and an invite can wait up to
/// a day for a host who has not pressed Play yet.
const DETAILS_FAST_LOOKS: u32 = 24;

/// LX5: after Accept, join details used to reach this PC only at the window's next
/// check (90 s while Play together is closed: the Mac run and the one-PC rehearsal of
/// 2026-11-29 both waited about 90 s). The backend now looks every `every` while an
/// accepted invite waits, whatever page is open, and tells the window when the book
/// changed. It ends when nothing waits (details arrived, revoked, declined or
/// expired). `record` writes one diagnostics line (port-actions.log).
pub(crate) async fn details_watch(
    hub: &Arc<SocialHub>,
    every: Duration,
    record: impl Fn(&str, Option<&str>, &Result<String, String>),
) {
    let mut failing = false;
    let mut looks = 0u32;
    loop {
        looks = looks.saturating_add(1);
        let look = hub.look_for_details().await;
        let next = if looks < DETAILS_FAST_LOOKS {
            every
        } else {
            every * 6
        };
        nosblox_diag::debug(
            "details.watch",
            None,
            nosblox_diag::fields!({
                "look": looks,
                "waiting": look.waiting,
                "changed": look.changed,
                "arrived": look.arrived.iter().map(|(invite, _)| invite.as_str()).collect::<Vec<_>>(),
                "error": look.error.as_deref().map(crate::diag::redact),
                "next_s": if look.waiting { Some(next.as_secs()) } else { None },
            }),
        );
        for (invite, package) in &look.arrived {
            if package == PORT_PACKAGE {
                record("details-received", Some(invite), &Ok(String::new()));
            }
        }
        match &look.error {
            // One line per run of failures, not one every few seconds.
            Some(error) if !failing => {
                record("details-check", None, &Err(error.clone()));
                failing = true;
            }
            Some(_) => {}
            None => failing = false,
        }
        if look.changed {
            hub.invites_changed();
        }
        if !look.waiting {
            hub.details_watch.store(false, Ordering::SeqCst);
            // An accept that came after this look but before the flag dropped found
            // the flag set and started nothing: carry on for it.
            if !hub.awaits_details().await || hub.details_watch.swap(true, Ordering::SeqCst) {
                return;
            }
        }
        let pause = if looks < DETAILS_FAST_LOOKS {
            every
        } else {
            every * 6
        };
        hub.details_pause(pause).await;
    }
}

/// Starts [`details_watch`] unless one runs.
pub(crate) fn spawn_details_watch(hub: &Arc<SocialHub>) {
    if hub.details_watch.swap(true, Ordering::SeqCst) {
        return;
    }
    let hub = Arc::clone(hub);
    tauri::async_runtime::spawn(async move {
        details_watch(&hub, DETAILS_EVERY, |action, invite, result| {
            if let Ok(ports) = Ports::locate() {
                ports.record(action, invite, result);
            }
        })
        .await;
    });
}

/// A `port-lobby` join's public facts: (`host:port`, protocol, rev, the prepared
/// digest's first 16 hex). Never its code.
pub(crate) fn join_facts(
    join: &Join,
) -> (Option<String>, Option<u16>, Option<String>, Option<String>) {
    match join {
        Join::PortLobby {
            host,
            port,
            protocol,
            rev,
            prepared,
            ..
        } => (
            Some(format!("{host}:{port}")),
            Some(*protocol),
            Some(rev.clone()),
            Some(prepared.chars().take(16).collect()),
        ),
        Join::Address { host, port } => (Some(format!("{host}:{port}")), None, None, None),
        _ => (None, None, None, None),
    }
}

/// `details.generate` (host): the lobby descriptor built for one accepted invite.
fn details_generated(
    entry: &HostedInvite,
    descriptor: &SessionDescriptor,
    lock_wait: LockWait,
    lobby_ms: u64,
    installed_ms: u64,
) {
    let (address, protocol, rev, prepared) = join_facts(&descriptor.join);
    nosblox_diag::info(
        "details.generate",
        Some(&entry.invite_id),
        nosblox_diag::fields!({
            "to": nosblox_diag::key(&entry.invitee.to_hex()),
            "address": address,
            "protocol": protocol,
            "rev": rev,
            "prepared": prepared,
            "session": descriptor.session_id,
            "package_version": entry.package_version,
            "lock_wait_ms": lock_wait.ms,
            "prev_holder": lock_wait.previous,
            "lobby_ms": lobby_ms,
            "installed_ms": installed_ms,
        }),
    );
}

/// `details.generate` (debug) for an accepted invite whose details cannot go out yet.
fn details_waiting(entry: &HostedInvite, reason: &str, lobby_ms: u64, installed_ms: Option<u64>) {
    nosblox_diag::debug(
        "details.generate",
        Some(&entry.invite_id),
        nosblox_diag::fields!({
            "to": nosblox_diag::key(&entry.invitee.to_hex()),
            "outcome": "waiting",
            "reason": reason,
            "lobby_ms": lobby_ms,
            "installed_ms": installed_ms,
        }),
    );
}

/// `details.received` (guest) once an awaited invite changed state in a look: joinable
/// (ready), or how it ended instead.
fn details_outcome(invite: &ReceivedInvite) {
    let outcome = match &invite.state {
        ReceivedInviteState::Accepted => return,
        ReceivedInviteState::Joinable { descriptor, .. } => {
            let (address, protocol, rev, prepared) = join_facts(&descriptor.join);
            nosblox_diag::info(
                "details.received",
                Some(&invite.invite_id),
                nosblox_diag::fields!({
                    "from": nosblox_diag::key(&invite.host.to_hex()),
                    "outcome": "ready",
                    "address": address,
                    "protocol": protocol,
                    "rev": rev,
                    "prepared": prepared,
                    "session": descriptor.session_id,
                }),
            );
            return;
        }
        ReceivedInviteState::Revoked => "INVITE_REVOKED",
        ReceivedInviteState::Expired => "INVITE_EXPIRED",
        _ => "STATE_CHANGED",
    };
    nosblox_diag::warn(
        "details.received",
        Some(&invite.invite_id),
        nosblox_diag::fields!({
            "from": nosblox_diag::key(&invite.host.to_hex()),
            "outcome": outcome,
        }),
    );
}

/// What [`SocialHub::revoke_port_sessions`] did: revoked, and still marked sent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RevokedPorts {
    pub revoked: usize,
    pub left: usize,
}

/// Lobbies (2026-11-30): a host runs one BO2Rust lobby at a time (SD13), so a received
/// BO2Rust invite is superseded once the same host sent a newer BO2Rust invite: that
/// host restarted or invited again, and the older lobby is gone. Newer means a later
/// expiry; nosblox sends every invite with the same lifetime (`MAX_INVITE_TTL_SECS`).
/// Equal expiries supersede nothing. Any newer invite counts, whatever its state
/// (Emma, 2026-11-30; kept for SL2). Join refuses a superseded lobby whether it is
/// Joinable or live Joined (SL2 rule 2). The window applies the same rule
/// (`supersededLobbies` in `inviteTimes.ts`); both pass one table of cases
/// (`apps/desktop/tests/replaced-invites.cases.mjs`, SL4 rule 4). Returns the
/// superseded invite ids.
pub(crate) fn superseded_port_invites(received: &[ReceivedInvite]) -> BTreeSet<String> {
    received
        .iter()
        .filter(|entry| {
            entry.package_id == PORT_PACKAGE
                && received.iter().any(|other| {
                    other.host == entry.host
                        && other.package_id == PORT_PACKAGE
                        && other.expires_at > entry.expires_at
                })
        })
        .map(|entry| entry.invite_id.clone())
        .collect()
}

/// SD15: how far a BO2Rust invite the game window may offer has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IngameStage {
    /// Not answered yet: Join in the game accepts it first.
    Pending,
    /// Accepted; the host's join details have not arrived.
    Accepted,
    /// Join details are here and may be used now.
    Joinable,
    /// Joined, and its lobby still runs (never offered; an in-game Join of it is done).
    Joined,
}

/// SD15: one received BO2Rust invite the game window may offer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IngameCandidate {
    pub invite_id: String,
    /// The host's public key, hex.
    pub host: String,
    pub host_npub: String,
    pub stage: IngameStage,
    /// `host:port` of a joinable lobby, so the one the window is in is left out.
    pub server: Option<String>,
}

/// What [`SocialHub::ingame_look`] found.
#[derive(Clone, Debug, Default)]
pub(crate) struct IngameLook {
    pub candidates: Vec<IngameCandidate>,
    /// The display name of each candidate, in the same order.
    pub names: Vec<String>,
    /// The join codes of the stored BO2Rust join details: no offer may carry one.
    pub codes: Vec<String>,
    /// The relay check failed; the next look tries again.
    pub error: Option<String>,
}

/// The join codes of every stored BO2Rust lobby descriptor (backend only, SD8).
fn port_codes(book: &InviteBook) -> Vec<String> {
    book.received
        .iter()
        .filter_map(|invite| match invite.state.descriptor().map(|d| &d.join) {
            Some(Join::PortLobby { code, .. }) => Some(code.clone()),
            _ => None,
        })
        .collect()
}

/// SD15: the received BO2Rust invites the game window may offer at `now`: pending,
/// accepted and waiting for join details, or joinable; not expired, revoked,
/// superseded (`superseded_port_invites`) or joined. Newest first (the later expiry;
/// every invite is sent with the same lifetime).
pub(crate) fn ingame_candidates(mut book: InviteBook, now: u64) -> Vec<IngameCandidate> {
    book.expire(now);
    let superseded = superseded_port_invites(&book.received);
    let mut found: Vec<(u64, IngameCandidate)> = book
        .received
        .iter()
        .filter(|invite| {
            invite.package_id == PORT_PACKAGE && !superseded.contains(&invite.invite_id)
        })
        .filter_map(|invite| {
            let (stage, server) = match &invite.state {
                ReceivedInviteState::Pending => (IngameStage::Pending, None),
                ReceivedInviteState::Accepted => (IngameStage::Accepted, None),
                ReceivedInviteState::Joinable { .. } => match invite.joinable_descriptor(now) {
                    Some(SessionDescriptor {
                        package_id,
                        join: Join::PortLobby { host, port, .. },
                        ..
                    }) if package_id == PORT_PACKAGE => {
                        (IngameStage::Joinable, Some(format!("{host}:{port}")))
                    }
                    _ => return None,
                },
                _ => return None,
            };
            Some((
                invite.expires_at,
                IngameCandidate {
                    invite_id: invite.invite_id.clone(),
                    host: invite.host.to_hex(),
                    host_npub: nosblox_social::npub(&invite.host),
                    stage,
                    server,
                },
            ))
        })
        .collect();
    found.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.invite_id.cmp(&b.1.invite_id))
    });
    found.into_iter().map(|(_, candidate)| candidate).collect()
}

/// SD15: one invite's stage for an in-game Join, or the closed failure code
/// (`ingame-invites.md` 2.3) for why it cannot be joined any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IngameNow {
    Stage(IngameStage),
    Gone(&'static str),
}

pub(crate) fn ingame_now(mut book: InviteBook, invite_id: &str, now: u64) -> IngameNow {
    book.expire(now);
    let superseded = superseded_port_invites(&book.received);
    let Some(invite) = book
        .received
        .iter()
        .find(|invite| invite.invite_id == invite_id)
    else {
        return IngameNow::Gone("FAILED");
    };
    if invite.package_id != PORT_PACKAGE {
        return IngameNow::Gone("FAILED");
    }
    if superseded.contains(invite_id) {
        return IngameNow::Gone("ENDED");
    }
    match &invite.state {
        ReceivedInviteState::Pending => IngameNow::Stage(IngameStage::Pending),
        ReceivedInviteState::Accepted => IngameNow::Stage(IngameStage::Accepted),
        ReceivedInviteState::Joinable { .. } if invite.joinable_descriptor(now).is_some() => {
            IngameNow::Stage(IngameStage::Joinable)
        }
        ReceivedInviteState::Joined { .. } if invite.joinable_descriptor(now).is_some() => {
            IngameNow::Stage(IngameStage::Joined)
        }
        ReceivedInviteState::Joined { .. } => IngameNow::Gone("ENDED"),
        ReceivedInviteState::Revoked => IngameNow::Gone("REVOKED"),
        ReceivedInviteState::Expired => IngameNow::Gone("EXPIRED"),
        _ => IngameNow::Gone("FAILED"),
    }
}

/// The descriptor of one current BO2Rust lobby invite that may be joined now (SL2
/// rule 2): Joinable, or a live Joined one (joining again from the same invite), not
/// expired and not superseded. Revoked, expired, superseded, ended, unknown or other
/// invites are refused. The invite book decides "joinable now"
/// (`ReceivedInvite::joinable_descriptor`); this adds the package and the replaced
/// rule, which the book cannot know.
pub(crate) fn port_join_target(
    mut book: InviteBook,
    invite_id: &str,
    now: u64,
) -> Result<SessionDescriptor, String> {
    book.expire(now);
    let superseded = superseded_port_invites(&book.received);
    let mut matches = book
        .received
        .into_iter()
        .filter(|entry| entry.invite_id == invite_id);
    let (Some(entry), None) = (matches.next(), matches.next()) else {
        return Err("SIGNAL_FLOW: This invite does not exist.".into());
    };
    let joinable = entry.joinable_descriptor(now).cloned();
    if superseded.contains(&entry.invite_id) && joinable.is_some() {
        return Err(
            "SIGNAL_FLOW: This lobby has ended: your friend sent you a newer invite. Use that one."
                .into(),
        );
    }
    match (joinable, &entry.state) {
        (Some(descriptor), _)
            if entry.package_id == PORT_PACKAGE
                && descriptor.package_id == PORT_PACKAGE
                && matches!(descriptor.join, Join::PortLobby { .. }) =>
        {
            Ok(descriptor)
        }
        (_, ReceivedInviteState::Revoked) => {
            Err("SIGNAL_FLOW: Your friend cancelled this invite.".into())
        }
        (_, ReceivedInviteState::Expired) => {
            Err("SIGNAL_FLOW: This invite expired. Ask your friend for a new one.".into())
        }
        (None, ReceivedInviteState::Joined { .. }) => {
            Err("SIGNAL_FLOW: This lobby has ended. Ask your friend for a new invite.".into())
        }
        _ => {
            Err("SIGNAL_FLOW: Only a BO2Rust lobby invite with join details can be joined.".into())
        }
    }
}

fn address(host: &str, port: u16) -> Result<SocketAddr, String> {
    if host.len() > 253 {
        return Err("INVALID_ADDRESS: The IP address is too long.".into());
    }
    // The Join schema has bare IP hosts, so add brackets only for IPv6.
    let raw = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    nosblox_connect::parse_user_address(&raw).map_err(|e| e.to_string())
}

/// Join details the window sends (`invite_send_session`). A `port-lobby` join, and
/// any join for a BO2Rust invite, is refused: only the backend builds those, from
/// `port-invite` output (P4.6), and BO2Rust has no address or link joins.
fn hosted_descriptor(entry: &HostedInvite, join: Join) -> Result<SessionDescriptor, String> {
    if matches!(join, Join::PortLobby { .. }) || entry.package_id == PORT_PACKAGE {
        return Err(
            "SIGNAL_INVALID: BO2Rust join details are sent automatically while you host.".into(),
        );
    }
    descriptor_for(entry, join)
}

/// The backend's own `port-lobby` descriptor for one hosted BO2Rust invite (D8):
/// the invite's package facts plus the running lobby's join.
pub(crate) fn port_descriptor(
    entry: &HostedInvite,
    join: Join,
) -> Result<SessionDescriptor, String> {
    if !matches!(join, Join::PortLobby { .. }) || entry.package_id != PORT_PACKAGE {
        return Err("SIGNAL_INVALID: Only a BO2Rust lobby join fits this invite.".into());
    }
    descriptor_for(entry, join)
}

fn descriptor_for(entry: &HostedInvite, join: Join) -> Result<SessionDescriptor, String> {
    join.validate().map_err(|e| e.to_string())?;
    if let Join::Address { host, port } = &join {
        address(host, *port)?;
    }
    let descriptor = SessionDescriptor {
        session_id: new_id(),
        package_id: entry.package_id.clone(),
        package_version: entry.package_version.clone(),
        package_sha256: entry.package_sha256.clone(),
        game_version: None,
        join,
    };
    descriptor.validate().map_err(|e| e.to_string())?;
    Ok(descriptor)
}

fn permitted_probe(mut book: InviteBook, host: &str, port: u16) -> Result<SocketAddr, String> {
    let addr = address(host, port)?;
    book.expire(nosblox_social::util::unix_now());
    let allowed = book.received.iter().any(|entry| match &entry.state {
        ReceivedInviteState::Joinable { descriptor, .. } => match &descriptor.join {
            Join::Address { host, port } => {
                address(host, *port).is_ok_and(|candidate| candidate == addr)
            }
            _ => false,
        },
        _ => false,
    });
    if !allowed {
        return Err(
            "SIGNAL_FLOW: Only an address in a current joinable invite can be checked.".into(),
        );
    }
    Ok(addr)
}

pub(crate) struct ProbeResult(nosblox_connect::Reachability);
impl IpcResponse for ProbeResult {
    fn body(self) -> tauri::Result<InvokeResponseBody> {
        use nosblox_connect::Reachability;
        let (status, extra) = match self.0 {
            Reachability::Reachable { elapsed_ms } => {
                ("reachable", vec![("elapsedMs", elapsed_ms.body()?)])
            }
            Reachability::Refused => ("refused", vec![]),
            Reachability::TimedOut => ("timedOut", vec![]),
            Reachability::Failed(error) => ("failed", vec![("error", error.body()?)]),
        };
        let mut extra = extra;
        extra.push(("status", status.body()?));
        fields(InvokeResponseBody::Json("{}".into()), extra)
    }
}

#[tauri::command]
pub(crate) async fn invites_get(
    hub: tauri::State<'_, Arc<SocialHub>>,
) -> Result<InviteLists, String> {
    let lists = hub.invites_get().await?;
    // An invite accepted before this app started still waits for its details.
    if hub.awaits_details().await {
        spawn_details_watch(hub.inner());
    }
    Ok(lists)
}
#[tauri::command]
pub(crate) async fn signal_reset_clock_floor(
    hub: tauri::State<'_, Arc<SocialHub>>,
    confirmed: Option<bool>,
) -> Result<(), String> {
    hub.signal_reset_clock_floor(confirmed).await
}
#[tauri::command]
pub(crate) async fn invites_sync(
    hub: tauri::State<'_, Arc<SocialHub>>,
    manual: Option<bool>,
    diag_op: Option<String>,
) -> Result<InviteSyncReport, String> {
    let (report, sent) = crate::diag::scoped(
        diag_op.as_deref(),
        hub.invites_sync_sent(manual == Some(true)),
    )
    .await?;
    // LX5: the window's check sends join details too; port-actions.log says so.
    if !sent.is_empty() {
        if let Ok(ports) = Ports::locate() {
            ports.sent(hub.inner(), sent);
        }
    }
    Ok(report)
}
#[tauri::command]
pub(crate) async fn invite_send(
    hub: tauri::State<'_, Arc<SocialHub>>,
    friend: String,
    package_id: String,
    note: Option<String>,
    diag_op: Option<String>,
) -> Result<SentInvite<HostedView>, String> {
    let started = std::time::Instant::now();
    let result = crate::diag::scoped(
        diag_op.as_deref(),
        hub.invite_send(friend, package_id, note),
    )
    .await;
    // `corr` is the new invite's ID; the note is never logged.
    crate::diag::port_action(
        "invite-send",
        result
            .as_ref()
            .ok()
            .map(|sent| sent.invite.0.invite_id.as_str()),
        diag_op.as_deref(),
        &result.as_ref().map(|_| String::new()).map_err(Clone::clone),
        Some(started.elapsed()),
    );
    result
}
#[tauri::command]
pub(crate) async fn invite_respond(
    hub: tauri::State<'_, Arc<SocialHub>>,
    invite_id: String,
    accept: bool,
    diag_op: Option<String>,
) -> Result<SentInvite<ReceivedView>, String> {
    let started = std::time::Instant::now();
    let result = crate::diag::scoped(
        diag_op.as_deref(),
        hub.invite_respond(invite_id.clone(), accept),
    )
    .await;
    // LX5: an Accept or Not now lands in port-actions.log with its error code, so a
    // refusal on another PC can be read without its screen.
    let logged = result.as_ref().map(|_| String::new()).map_err(Clone::clone);
    let action = if accept { "accept" } else { "decline" };
    match Ports::locate() {
        Ok(ports) => ports.with_op(diag_op.as_deref()).record_timed(
            action,
            Some(&invite_id),
            &logged,
            Some(started.elapsed()),
        ),
        Err(_) => crate::diag::port_action(
            action,
            Some(&invite_id),
            diag_op.as_deref(),
            &logged,
            Some(started.elapsed()),
        ),
    }
    let result = result?;
    // LX5: the join details come by themselves, whatever page the player opens.
    if accept {
        spawn_details_watch(hub.inner());
    }
    Ok(result)
}
#[tauri::command]
pub(crate) async fn invite_send_session(
    hub: tauri::State<'_, Arc<SocialHub>>,
    invite_id: String,
    join: Join,
) -> Result<SentInvite<HostedView>, String> {
    hub.invite_send_session(invite_id, join).await
}
#[tauri::command]
pub(crate) async fn invite_revoke(
    hub: tauri::State<'_, Arc<SocialHub>>,
    invite_id: String,
    diag_op: Option<String>,
) -> Result<SentInvite<HostedView>, String> {
    let started = std::time::Instant::now();
    let result =
        crate::diag::scoped(diag_op.as_deref(), hub.invite_revoke(invite_id.clone())).await;
    crate::diag::port_action(
        "invite-revoke",
        Some(&invite_id),
        diag_op.as_deref(),
        &result.as_ref().map(|_| String::new()).map_err(Clone::clone),
        Some(started.elapsed()),
    );
    result
}
#[tauri::command]
pub(crate) async fn invite_mark_joined(
    hub: tauri::State<'_, Arc<SocialHub>>,
    invite_id: String,
) -> Result<ReceivedView, String> {
    hub.invite_mark_joined(invite_id).await
}
#[tauri::command]
pub(crate) async fn connect_candidates(port: u16) -> Result<Vec<Join>, String> {
    if port == 0 {
        return Err("INVALID_ADDRESS: The port must be between 1 and 65535.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        nosblox_connect::lan_candidates(port)
            .into_iter()
            .map(|candidate| Join::Address {
                host: candidate.addr.ip().to_string(),
                port: candidate.addr.port(),
            })
            .collect()
    })
    .await
    .map_err(|_| "INTERNAL: Local addresses could not be read.".into())
}
#[tauri::command]
pub(crate) async fn connect_probe(
    hub: tauri::State<'_, Arc<SocialHub>>,
    host: String,
    port: u16,
) -> Result<ProbeResult, String> {
    hub.connect_probe(host, port).await
}

#[cfg(test)]
#[path = "signal_tests.rs"]
mod tests;
