//! Zap tip commands (docs/design/verification-and-tips.md 3.9, 3.12 and 3.13; row
//! ZT7 and the backend of ZT11).
//!
//! Thin wrappers over the tip flow of `nosblox-social`, which holds the session, the
//! provider client, the signer and the receipt watch. This crate makes no HTTP
//! request of its own. The window supplies no URL, no key, no invoice and no share:
//!
//! - a target is a contact's public key (the flow checks the follow list) or one of
//!   the two package ids, whose recipients this backend reads from the catalog
//!   through the CLI and checks itself;
//! - the wallet command takes a zap id only; the invoice is the one the flow holds
//!   and checked, and it reaches the shell through `admit::open_wallet`.
//!
//! Locks. Only `zap_open` and `zap_history` may start the service; they hold the
//! hub's identity lock while it starts or is copied and release it before any tip
//! step. Every other command uses the running service without that lock, and with no
//! service there is no live session (`ZAP_SESSION_EXPIRED`). A session belongs to
//! the service of one identity: when the identity changes that service is shut down,
//! which ends the session, so a step in flight and every later step get
//! `ZAP_SESSION_EXPIRED`.
//!
//! Every error is a fixed sentence with a code. nosblox does not pay and never
//! learns whether the player paid: nothing here words a payment result.
//!
//! `zap_network` names the invoice network this build accepts: `mainnet`, or
//! `regtest` in a regtest lab build (cargo feature `zap-lab`). It reads a constant
//! of the build and nothing else, so the window can label a lab build.
use crate::{
    admit,
    ports::{lower_hex, PORT_PACKAGE},
    social::SocialHub,
};
use nosblox_social::zap::{
    build_network_name, TipRecipient, TipRole, ZapInvoice, ZapOpened, ZapResolved, ZapReview,
    ZapStatus, ZapTarget,
};
use nosblox_social::zap_history::ZapHistoryEntry;
use nosblox_social::zap_request::ZapMode;
use nosblox_social::zap_split::{
    MAX_TIP_RECIPIENTS, MAX_TOTAL_SAT, MAX_WEIGHT, MIN_TOTAL_SAT, MIN_WEIGHT,
};
use nosblox_social::{ErrorCode, SocialError, SocialService};
use std::{collections::BTreeMap, sync::Arc};
use tauri::ipc::{InvokeBody, InvokeResponseBody};

/// The packages a tip can name: the two the catalog runs. Checked before any CLI call.
pub(crate) const TIP_PACKAGES: [&str; 2] = ["skycraft", PORT_PACKAGE];
/// Session and zap ids are 32 lower-case hex characters (`signal::new_id`).
const ID_CHARS: usize = 32;

fn fixed(code: ErrorCode, message: &'static str) -> String {
    SocialError::new(code, message).to_string()
}

pub(crate) fn target_refused() -> String {
    fixed(
        ErrorCode::ZapTargetRefused,
        "Only people you follow and packages in your catalog can be tipped.",
    )
}

pub(crate) fn recipients_invalid() -> String {
    fixed(
        ErrorCode::ZapRecipientsInvalid,
        "This package's tip recipients are not valid, so it cannot be tipped.",
    )
}

pub(crate) fn no_recipients() -> String {
    fixed(
        ErrorCode::ZapNoRecipients,
        "This package lists no one to tip.",
    )
}

fn session_expired() -> String {
    fixed(
        ErrorCode::ZapSessionExpired,
        "This tip is no longer open. Start it again.",
    )
}

fn mode_unavailable() -> String {
    fixed(
        ErrorCode::ZapModeUnavailable,
        "That kind of tip is not offered here. Choose another.",
    )
}

fn identity_missing() -> String {
    fixed(
        ErrorCode::IdentityMissing,
        "Create or import an identity first.",
    )
}

fn role(name: &str) -> Option<TipRole> {
    match name {
        "author" => Some(TipRole::Author),
        "porter" => Some(TipRole::Porter),
        "upstream" => Some(TipRole::Upstream),
        "component" => Some(TipRole::Component),
        _ => None,
    }
}

/// A package's `tipRecipients` from `catalog <id>` JSON (3.12). The CLI prints the
/// manifest as written and this crate does not depend on `nosblox-core`, so every
/// rule is checked here:
///
/// - the JSON `id` equals the requested id;
/// - an absent `tipRecipients` is an empty list (the caller answers
///   `ZAP_NO_RECIPIENTS`); otherwise it is an array of at most 8 objects, each with
///   exactly `pubkey`, `weight` and `role`;
/// - `pubkey` is 64 lower-case hex and a public key (a point on the curve);
/// - `weight` is an integer from 1 to 10,000;
/// - `role` is `author`, `porter`, `upstream` or `component`;
/// - no public key appears twice.
///
/// Anything else is `ZAP_RECIPIENTS_INVALID`. The limit of 8 is a tip-side rule;
/// manifest validation is unchanged.
pub(crate) fn tip_recipients(id: &str, manifest: &str) -> Result<Vec<TipRecipient>, String> {
    let InvokeBody::Json(value) = InvokeBody::Json(
        InvokeResponseBody::Json(manifest.into())
            .deserialize()
            .map_err(|_| recipients_invalid())?,
    ) else {
        return Err(recipients_invalid());
    };
    if value["id"].as_str() != Some(id) {
        return Err(recipients_invalid());
    }
    let Some(list) = value.get("tipRecipients") else {
        return Ok(Vec::new());
    };
    let list = list
        .as_array()
        .filter(|list| list.len() <= MAX_TIP_RECIPIENTS)
        .ok_or_else(recipients_invalid)?;
    let mut seen: Vec<&str> = Vec::with_capacity(list.len());
    let mut recipients = Vec::with_capacity(list.len());
    for entry in list {
        let fields = entry
            .as_object()
            .filter(|fields| fields.len() == 3)
            .ok_or_else(recipients_invalid)?;
        let (Some(pubkey), Some(weight), Some(role)) = (
            fields.get("pubkey").and_then(|value| value.as_str()),
            fields.get("weight").and_then(|value| value.as_u64()),
            fields
                .get("role")
                .and_then(|value| value.as_str())
                .and_then(role),
        ) else {
            return Err(recipients_invalid());
        };
        if !lower_hex(pubkey, 64)
            || !(MIN_WEIGHT..=MAX_WEIGHT).contains(&weight)
            || seen.contains(&pubkey)
        {
            return Err(recipients_invalid());
        }
        // `parse_public_key` takes any 32 bytes of hex; `xonly` is the curve check.
        let key = nosblox_social::parse_public_key(pubkey)
            .ok()
            .filter(|key| key.xonly().is_ok())
            .ok_or_else(recipients_invalid)?;
        seen.push(pubkey);
        recipients.push(TipRecipient {
            pubkey: key,
            weight,
            role,
        });
    }
    Ok(recipients)
}

/// What the window may name: a contact's public key or a known package id.
#[derive(Debug, PartialEq, Eq)]
enum Wanted<'a> {
    Contact(&'a str),
    Package(&'static str),
}

/// `{ kind: "contact", pubkey }` or `{ kind: "package", packageId }`, with exactly
/// those members. `pubkey` is 64 lower-case hex; `packageId` is one of
/// `TIP_PACKAGES`. Anything else is `ZAP_TARGET_REFUSED`.
fn wanted(target: &BTreeMap<String, String>) -> Result<Wanted<'_>, String> {
    let member = |name: &str| target.get(name).map(String::as_str);
    let found = match (target.len(), member("kind")) {
        (2, Some("contact")) => member("pubkey")
            .filter(|pubkey| lower_hex(pubkey, 64))
            .map(Wanted::Contact),
        (2, Some("package")) => member("packageId")
            .and_then(|id| TIP_PACKAGES.into_iter().find(|known| *known == id))
            .map(Wanted::Package),
        _ => None,
    };
    found.ok_or_else(target_refused)
}

/// A session or zap id as the flow makes them; any other text names no live session.
fn live_id(id: &str) -> Result<&str, String> {
    if lower_hex(id, ID_CHARS) {
        Ok(id)
    } else {
        Err(session_expired())
    }
}

/// A whole number of sats from 1 to 1,000,000 as the window sent it. Anything else
/// becomes 0, which the flow refuses with `ZAP_AMOUNT_RANGE` in its own order (a
/// session that is gone is still `ZAP_SESSION_EXPIRED`).
fn whole_sats(total: f64) -> u64 {
    let (min, max) = (MIN_TOTAL_SAT as f64, MAX_TOTAL_SAT as f64);
    if total.fract() == 0.0 && (min..=max).contains(&total) {
        total as u64
    } else {
        0
    }
}

/// A recipient index from 0 to 7 as the window sent it. Anything else becomes an
/// index no session has, which the flow refuses with `ZAP_NOT_REVIEWED` in its own
/// order.
fn recipient_index(index: f64) -> usize {
    if index.fract() == 0.0 && (0.0..MAX_TIP_RECIPIENTS as f64).contains(&index) {
        index as usize
    } else {
        usize::MAX
    }
}

fn mode(name: &str) -> Option<ZapMode> {
    match name {
        "public" => Some(ZapMode::Public),
        "anonymous" => Some(ZapMode::Anonymous),
        "private" => Some(ZapMode::Private),
        _ => None,
    }
}

/// A lookup's error as the window may see it: the three fixed refusals pass, and
/// anything else (a CLI error can hold paths) becomes `ZAP_RECIPIENTS_INVALID`.
pub(crate) fn lookup_error(error: String) -> String {
    if [target_refused(), recipients_invalid(), no_recipients()].contains(&error) {
        error
    } else {
        recipients_invalid()
    }
}

impl SocialHub {
    /// The running service, never started here: without one no session is live.
    async fn zap_running(&self) -> Result<Arc<SocialService>, String> {
        self.running_service().await.ok_or_else(session_expired)
    }

    /// Ends the session this hub opened last, if it is still open. A new open ends
    /// the earlier session whatever becomes of the new one, also when the new one is
    /// refused here before it reaches the flow.
    async fn zap_end_previous(&self) {
        let previous = self.zap_session.lock().unwrap().take();
        if let (Some(id), Some(service)) = (previous, self.running_service().await) {
            let _ = service.zap_close(&id).await;
        }
    }

    /// `zap_open`: reads each recipient's newest kind 0 from the player's read
    /// relays and resolves the Lightning address offline. No HTTP request and no DNS
    /// lookup. A package's recipients come from the catalog through the CLI; a
    /// refused target or list contacts no relay and no provider.
    pub(crate) async fn zap_open(
        self: &Arc<Self>,
        target: BTreeMap<String, String>,
    ) -> Result<ZapOpened, String> {
        self.zap_end_previous().await;
        let target = match wanted(&target)? {
            Wanted::Contact(pubkey) => ZapTarget::Contact {
                pubkey: nosblox_social::parse_public_key(pubkey).map_err(|_| target_refused())?,
            },
            Wanted::Package(id) => {
                let recipients = self
                    .packages
                    .tip_recipients(id)
                    .await
                    .map_err(lookup_error)?;
                if recipients.is_empty() {
                    return Err(no_recipients());
                }
                ZapTarget::Package { recipients }
            }
        };
        // The identity lock is released when this returns, before any relay is read.
        let service = self
            .optional_service()
            .await?
            .ok_or_else(identity_missing)?;
        let opened = service.zap_open(target).await.map_err(|e| e.to_string())?;
        *self.zap_session.lock().unwrap() = Some(opened.session_id.clone());
        Ok(opened)
    }

    /// `zap_resolve`: the pay-request GETs, after the player pressed Continue.
    pub(crate) async fn zap_resolve(&self, session_id: String) -> Result<ZapResolved, String> {
        let service = self.zap_running().await?;
        service
            .zap_resolve(live_id(&session_id)?)
            .await
            .map_err(|e| e.to_string())
    }

    /// `zap_review`: fixes total, comment and mode; the flow computes every share.
    pub(crate) async fn zap_review(
        &self,
        session_id: String,
        total_sat: f64,
        comment: String,
        mode_name: String,
    ) -> Result<ZapReview, String> {
        let service = self.zap_running().await?;
        let session_id = live_id(&session_id)?;
        let Some(mode) = mode(&mode_name) else {
            // Not one of the three modes. The flow is asked with a total it always
            // refuses, so nothing is fixed and its own order still answers first: a
            // session that is gone is `ZAP_SESSION_EXPIRED` here too.
            let probe = service.zap_review(session_id, 0, "", ZapMode::Private);
            return Err(match probe.await {
                Err(error) if error.code != ErrorCode::ZapAmountRange => error.to_string(),
                _ => mode_unavailable(),
            });
        };
        service
            .zap_review(session_id, whole_sats(total_sat), &comment, mode)
            .await
            .map_err(|e| e.to_string())
    }

    /// `zap_prepare`: one recipient's checked invoice, from the reviewed values only.
    pub(crate) async fn zap_prepare(
        &self,
        session_id: String,
        index: f64,
    ) -> Result<ZapInvoice, String> {
        let service = self.zap_running().await?;
        service
            .zap_prepare(live_id(&session_id)?, recipient_index(index))
            .await
            .map_err(|e| e.to_string())
    }

    /// `zap_open_wallet`: `lightning:` plus the invoice the flow holds for `zap_id`,
    /// and nothing else, handed to `open` (the pattern of `open_auth_url_with`). An
    /// expired invoice is `ZAP_INVOICE_EXPIRED`. The string is checked here and
    /// again at the real sink. `open` runs off the async runtime.
    pub(crate) async fn zap_open_wallet_with(
        &self,
        zap_id: String,
        open: impl FnOnce(&str) -> Result<(), String> + Send + 'static,
    ) -> Result<(), String> {
        let service = self.zap_running().await?;
        let invoice = service
            .zap_wallet_invoice(live_id(&zap_id)?)
            .await
            .map_err(|e| e.to_string())?;
        let uri = format!("lightning:{invoice}");
        admit::wallet_uri(&uri)?;
        tauri::async_runtime::spawn_blocking(move || open(&uri))
            .await
            .map_err(|_| admit::wallet_open_failed())?
    }

    /// `zap_status`: the receipt state of one shown invoice. No network.
    pub(crate) async fn zap_status(&self, zap_id: String) -> Result<ZapStatus, String> {
        let service = self.zap_running().await?;
        service
            .zap_status(live_id(&zap_id)?)
            .await
            .map_err(|e| e.to_string())
    }

    /// `zap_close`: ends the session and stops its watches.
    pub(crate) async fn zap_close(&self, session_id: String) -> Result<(), String> {
        let service = self.zap_running().await?;
        let session_id = live_id(&session_id)?;
        let closed = service
            .zap_close(session_id)
            .await
            .map_err(|e| e.to_string());
        let mut last = self.zap_session.lock().unwrap();
        if last.as_deref() == Some(session_id) {
            *last = None;
        }
        closed
    }

    /// `zap_history`: the invoices shown on this PC for this identity, oldest first.
    /// No identity has no history.
    pub(crate) async fn zap_history(self: &Arc<Self>) -> Result<Vec<ZapHistoryEntry>, String> {
        let Some(service) = self.optional_service().await? else {
            return Ok(Vec::new());
        };
        tauri::async_runtime::spawn_blocking(move || {
            service.zap_history().map_err(|e| e.to_string())
        })
        .await
        .map_err(|_| fixed(ErrorCode::Internal, "The tip history could not be read."))?
    }
}

#[tauri::command]
pub(crate) async fn zap_open(
    hub: tauri::State<'_, Arc<SocialHub>>,
    target: BTreeMap<String, String>,
) -> Result<ZapOpened, String> {
    hub.zap_open(target).await
}

#[tauri::command]
pub(crate) async fn zap_resolve(
    hub: tauri::State<'_, Arc<SocialHub>>,
    session_id: String,
) -> Result<ZapResolved, String> {
    hub.zap_resolve(session_id).await
}

#[tauri::command]
pub(crate) async fn zap_review(
    hub: tauri::State<'_, Arc<SocialHub>>,
    session_id: String,
    total_sat: f64,
    comment: String,
    mode: String,
) -> Result<ZapReview, String> {
    hub.zap_review(session_id, total_sat, comment, mode).await
}

#[tauri::command]
pub(crate) async fn zap_prepare(
    hub: tauri::State<'_, Arc<SocialHub>>,
    session_id: String,
    recipient_index: f64,
) -> Result<ZapInvoice, String> {
    hub.zap_prepare(session_id, recipient_index).await
}

/// The window sends a zap id and nothing else: no invoice, no address.
#[tauri::command]
pub(crate) async fn zap_open_wallet(
    hub: tauri::State<'_, Arc<SocialHub>>,
    zap_id: String,
) -> Result<(), String> {
    hub.zap_open_wallet_with(zap_id, admit::open_wallet).await
}

#[tauri::command]
pub(crate) async fn zap_status(
    hub: tauri::State<'_, Arc<SocialHub>>,
    zap_id: String,
) -> Result<ZapStatus, String> {
    hub.zap_status(zap_id).await
}

#[tauri::command]
pub(crate) async fn zap_close(
    hub: tauri::State<'_, Arc<SocialHub>>,
    session_id: String,
) -> Result<(), String> {
    hub.zap_close(session_id).await
}

#[tauri::command]
pub(crate) async fn zap_history(
    hub: tauri::State<'_, Arc<SocialHub>>,
) -> Result<Vec<ZapHistoryEntry>, String> {
    hub.zap_history().await
}

/// `{ "network": "<name>" }`: the invoice network this build's tips accept. No
/// argument, no I/O, no hub: the name is fixed when the app is built.
#[tauri::command]
pub(crate) fn zap_network() -> BTreeMap<&'static str, &'static str> {
    BTreeMap::from([("network", build_network_name())])
}

#[cfg(test)]
#[path = "zap_tests.rs"]
mod tests;
