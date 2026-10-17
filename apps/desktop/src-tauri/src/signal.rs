//! Typed invite IPC. Package facts come from the CLI; connectivity sees no keys.
use crate::{bridge, social::SocialHub};
use nosblox_social::signal::{
    compat, new_id, Compat, HostedInvite, InstalledPackage, InviteBook, Join, ReceivedInvite,
    ReceivedInviteState, SessionDescriptor, MAX_INVITE_TTL_SECS,
};
use nosblox_social::{IdentityKind, InboxReport, SendReport};
use std::{
    collections::BTreeMap, future::Future, net::SocketAddr, pin::Pin, sync::Arc, time::Duration,
};
use tauri::ipc::{InvokeBody, InvokeResponseBody, IpcResponse};

pub(crate) type Lookup<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// Small seam for fixture package facts, without a CLI or real game installation.
pub(crate) trait PackageLookup: Send + Sync {
    fn package<'a>(&'a self, id: &'a str) -> Lookup<'a, InstalledPackage>;
    fn installed<'a>(&'a self, id: &'a str) -> Lookup<'a, Option<InstalledPackage>>;
    fn playing(&self) -> Lookup<'_, Option<(String, String)>> {
        Box::pin(async { Ok(None) })
    }
}

pub(crate) struct CliPackages;
impl CliPackages {
    pub(crate) fn active_package(body: InvokeResponseBody) -> Result<Option<String>, String> {
        let InvokeBody::Json(value) = InvokeBody::Json(body.deserialize().map_err(ipc_error)?)
        else {
            return Err(ipc_error("JSON required"));
        };
        let entries = value
            .as_array()
            .ok_or_else(|| ipc_error("status array required"))?;
        // The supported catalog is bounded to SkyCraft. Unknown packages never
        // turn into lookups, paths or activity shared with friends.
        Ok(entries
            .iter()
            .find(|entry| {
                entry["package"] == "skycraft"
                    && entry["session_active"].as_bool() == Some(true)
                    && entry["session_error"].as_str().is_none_or(str::is_empty)
            })
            .map(|_| "skycraft".to_string()))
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
            entry["package"].as_str() == Some(id) && entry["state"].as_str() == Some("deployed")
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

impl PackageLookup for CliPackages {
    fn playing(&self) -> Lookup<'_, Option<(String, String)>> {
        Box::pin(async {
            if !cfg!(windows) || !bridge::CliBridge::locate()?.binary.is_file() {
                return Ok(None);
            }
            let Some(id) =
                Self::active_package(bridge::status().await?.body().map_err(ipc_error)?)?
            else {
                return Ok(None);
            };
            // Read the title from the admitted manifest on the Rust side.
            let body = bridge::package_get(id.clone())
                .await?
                .body()
                .map_err(ipc_error)?;
            let InvokeBody::Json(value) = InvokeBody::Json(body.deserialize().map_err(ipc_error)?)
            else {
                return Err(ipc_error("JSON required"));
            };
            let title = value["repo"]
                .as_str()
                .and_then(|repo| repo.trim_end_matches('/').rsplit('/').next())
                .filter(|title| !title.is_empty())
                .unwrap_or(&id)
                .chars()
                .take(64)
                .collect();
            Ok(Some((id, title)))
        })
    }
    fn package<'a>(&'a self, id: &'a str) -> Lookup<'a, InstalledPackage> {
        Box::pin(async move {
            // Exactly the existing package_get bridge path and package admission.
            let body = bridge::package_get(id.to_owned())
                .await?
                .body()
                .map_err(ipc_error)?;
            let InvokeBody::Json(value) = InvokeBody::Json(body.deserialize().map_err(ipc_error)?)
            else {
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
        })
    }

    fn installed<'a>(&'a self, id: &'a str) -> Lookup<'a, Option<InstalledPackage>> {
        Box::pin(async move {
            // The CLI transport is unavailable off Windows. This is not an install.
            if !cfg!(windows) {
                return Ok(None);
            }
            if !bridge::CliBridge::locate()?.binary.is_file() {
                return Ok(None);
            }
            Self::installed_status(id, bridge::status().await?.body().map_err(ipc_error)?)
        })
    }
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
        fields(
            self.invite,
            vec![("hostNpub", npub.body()?), ("compat", self.compat.body()?)],
        )
    }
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

/// Ledger facts for one command: at most one CLI status run per package id.
/// A failed lookup is kept as unknown, so it is not retried within the call.
#[derive(Default)]
struct LedgerCache(BTreeMap<String, Option<Option<InstalledPackage>>>);

impl SocialHub {
    async fn ledger(&self, cache: &mut LedgerCache, id: &str) -> Option<Option<InstalledPackage>> {
        if let Some(known) = cache.0.get(id) {
            return known.clone();
        }
        let installed = self.packages.installed(id).await.ok();
        cache.0.insert(id.to_owned(), installed.clone());
        installed
    }

    /// Never fails: a failed lookup reads as unknown compatibility (null), so it
    /// cannot hide other invites or report failure after a committed change.
    /// Joined is terminal and the UI shows no compatibility for it: no lookup.
    async fn received_view_with(
        &self,
        invite: ReceivedInvite,
        cache: &mut LedgerCache,
    ) -> ReceivedView {
        let compatibility = match &invite.state {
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
        // Cached reads also honor wall-clock expiry, without an inbox sync or disk write.
        book.expire(nosblox_social::util::unix_now());
        let mut cache = LedgerCache::default();
        let mut received = vec![];
        for invite in book.received {
            received.push(self.received_view_with(invite, &mut cache).await);
        }
        InviteLists {
            hosted: book.hosted.into_iter().map(HostedView).collect(),
            received,
        }
    }

    pub(crate) async fn invites_get(self: &Arc<Self>) -> Result<InviteLists, String> {
        let _operation = self.identity_mutation.lock().await;
        Ok(self
            .invite_lists(self.signal_locked().await?.invites())
            .await)
    }

    pub(crate) async fn invites_sync(self: &Arc<Self>) -> Result<InviteSyncReport, String> {
        let _operation = self.identity_mutation.lock().await;
        let kind = self.invite_identity_locked().await?;
        let signal = self.signal_locked().await?;
        // Watch identities cannot decrypt. Listing/sync still work without pretending
        // a relay answered, or claiming receipt of any encrypted message.
        let inbox = if kind == IdentityKind::ReadOnly {
            None
        } else {
            Some(signal.sync_inbox().await.map_err(|e| e.to_string())?)
        };
        Ok(InviteSyncReport {
            inbox,
            invites: self.invite_lists(signal.invites()).await,
        })
    }

    pub(crate) async fn invite_send(
        self: &Arc<Self>,
        friend: String,
        package_id: String,
        note: Option<String>,
    ) -> Result<SentInvite<HostedView>, String> {
        let _operation = self.identity_mutation.lock().await;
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
        let _operation = self.identity_mutation.lock().await;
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
        let _operation = self.identity_mutation.lock().await;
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
        let _operation = self.identity_mutation.lock().await;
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
        let _operation = self.identity_mutation.lock().await;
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
        let _operation = self.identity_mutation.lock().await;
        let addr = permitted_probe(self.signal_locked().await?.invites(), &host, port)?;
        tauri::async_runtime::spawn_blocking(move || {
            ProbeResult(nosblox_connect::probe_tcp(addr, Duration::from_secs(3)))
        })
        .await
        .map_err(|_| "INTERNAL: The address check could not finish.".into())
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

fn hosted_descriptor(entry: &HostedInvite, join: Join) -> Result<SessionDescriptor, String> {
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
    hub.invites_get().await
}
#[tauri::command]
pub(crate) async fn invites_sync(
    hub: tauri::State<'_, Arc<SocialHub>>,
) -> Result<InviteSyncReport, String> {
    hub.invites_sync().await
}
#[tauri::command]
pub(crate) async fn invite_send(
    hub: tauri::State<'_, Arc<SocialHub>>,
    friend: String,
    package_id: String,
    note: Option<String>,
) -> Result<SentInvite<HostedView>, String> {
    hub.invite_send(friend, package_id, note).await
}
#[tauri::command]
pub(crate) async fn invite_respond(
    hub: tauri::State<'_, Arc<SocialHub>>,
    invite_id: String,
    accept: bool,
) -> Result<SentInvite<ReceivedView>, String> {
    hub.invite_respond(invite_id, accept).await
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
) -> Result<SentInvite<HostedView>, String> {
    hub.invite_revoke(invite_id).await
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
