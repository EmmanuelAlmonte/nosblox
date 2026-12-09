//! Diagnostics of this crate (docs/design/diagnostics.md 4.2 to 4.6).
//!
//! Records go through `nosblox_diag`; the host process (desktop, CLI) calls
//! `nosblox_diag::init`, never this library. Nothing here takes a secret: keys
//! go through [`nosblox_diag::key`], relay reasons and errors through
//! [`nosblox_diag::text`], and signaling messages through [`message_fields`],
//! which copies a fixed list of fields and never the note, the revoke reason, a
//! game link or a join code.

use crate::signal::{Join, SignalMessage};
use futures::StreamExt;
use nosblox_diag::{Level, enabled, key, text, unix};
use nostr::event::Kind;
use nostr::message::RelayMessage;
use nostr::types::RelayUrl;
use nostr_sdk::client::{Client, ClientNotification};
use nostr_sdk::monitor::{Monitor, MonitorNotification};
use serde_json::{Map, Value, json};
use std::future::Future;
use std::sync::Mutex;
use std::time::Instant;
use tokio::sync::{Mutex as AsyncMutex, MutexGuard};
use tokio::task::JoinHandle;

pub(crate) use crate::transport::diag_wire::{ms, short, url};
use crate::transport::diag_wire::{note_event, take_req, take_sent_kind};

/// The operation context of a caller (docs/design/diagnostics.md section 3).
#[derive(Clone, Default)]
struct Context {
    op: Option<String>,
    purpose: Option<String>,
}

tokio::task_local! {
    static CONTEXT: Context;
}

/// Runs `future` with `op` as the diagnostics operation ID: every record this
/// crate writes for it carries `op`, so the desktop can tie a UI action to the
/// relay work it caused. Additive; calls without it log without `op`.
pub async fn with_op<F: Future>(op: impl Into<String>, future: F) -> F::Output {
    let purpose = context().purpose;
    CONTEXT
        .scope(
            Context {
                op: Some(op.into()),
                purpose,
            },
            future,
        )
        .await
}

/// Like [`with_op`], also naming why the work runs (`manual`, `check`,
/// `live-wake`, `details-watch`, `before-join`, …).
pub async fn with_op_purpose<F: Future>(op: Option<&str>, purpose: &str, future: F) -> F::Output {
    let current = context();
    CONTEXT
        .scope(
            Context {
                op: op.map(str::to_owned).or(current.op),
                purpose: Some(purpose.to_owned()),
            },
            future,
        )
        .await
}

fn context() -> Context {
    CONTEXT.try_with(Context::clone).unwrap_or_default()
}

/// The current operation ID, if a caller set one.
pub(crate) fn op() -> Option<String> {
    context().op
}

/// The current purpose, if a caller set one.
pub(crate) fn purpose() -> Option<String> {
    context().purpose
}

/// One record with the caller's `op`.
pub(crate) fn rec(level: Level, event: &str, corr: Option<&str>, fields: Value) {
    if enabled(level) {
        nosblox_diag::record(level, event, corr, op().as_deref(), fields);
    }
}

#[derive(Clone, Copy)]
pub struct LockWait {
    pub ms: u64,
    /// Last owner in queue order. Other callers may also have held the lock during the wait.
    pub previous: Option<&'static str>,
}

pub type OperationGuard<'a> = MutexGuard<'a, Option<&'static str>>;

/// Time an existing serialization lock. The diagnostic label is stored under
/// that same lock so it follows the order in which callers acquire it.
pub async fn lock_timed<'a>(
    mutex: &'a AsyncMutex<Option<&'static str>>,
    event: &'static str,
    operation: &'static str,
    corr: Option<&str>,
) -> (OperationGuard<'a>, LockWait) {
    let started = Instant::now();
    let mut guard = mutex.lock().await;
    let wait = LockWait {
        ms: ms(started),
        previous: guard.replace(operation),
    };
    if wait.ms >= 50 && enabled(Level::Debug) {
        rec(
            Level::Debug,
            event,
            corr,
            json!({
                "operation": operation, "wait_ms": wait.ms,
                "previous": wait.previous, "purpose": purpose(),
            }),
        );
    }
    (guard, wait)
}

/// Records kept until a state change is saved: invite events are written only
/// once the change they describe is durable.
#[derive(Default)]
pub(crate) struct Deferred(Vec<(Level, &'static str, Option<String>, Value)>);

impl Deferred {
    pub(crate) fn push(
        &mut self,
        level: Level,
        event: &'static str,
        corr: Option<&str>,
        fields: Value,
    ) {
        if enabled(level) {
            self.0.push((level, event, corr.map(str::to_owned), fields));
        }
    }

    pub(crate) fn emit(self) {
        for (level, event, corr, fields) in self.0 {
            rec(level, event, corr.as_deref(), fields);
        }
    }
}

/// The stable code of a `CODE: message` text (a `SocialError`, a `Rejection`
/// or a `FlowError` display), else the whole text, bounded.
pub(crate) fn code_of(value: &str) -> String {
    match value.split_once(':') {
        Some((code, _))
            if !code.is_empty()
                && code
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') =>
        {
            code.to_owned()
        }
        _ => text(value),
    }
}

pub(crate) fn type_name(message: &SignalMessage) -> &'static str {
    match message {
        SignalMessage::Presence { .. } => "presence",
        SignalMessage::Invite { .. } => "invite",
        SignalMessage::InviteResponse { .. } => "invite-response",
        SignalMessage::Session { .. } => "session",
        SignalMessage::Revoke { .. } => "revoke",
    }
}

/// The invite ID a message belongs to: the cross-machine `corr`.
pub(crate) fn corr(message: &SignalMessage) -> Option<&str> {
    match message {
        SignalMessage::Presence { .. } => None,
        SignalMessage::Invite { invite_id, .. }
        | SignalMessage::InviteResponse { invite_id, .. }
        | SignalMessage::Session { invite_id, .. }
        | SignalMessage::Revoke { invite_id, .. } => Some(invite_id),
    }
}

/// A whitelist of a message's fields. Never the note, a revoke reason, a game
/// link or a join code: only that they are present.
pub(crate) fn message_fields(message: &SignalMessage) -> Map<String, Value> {
    let mut fields = Map::new();
    fields.insert("type".into(), type_name(message).into());
    fields.insert("msg".into(), message.id().into());
    fields.insert("sent_at".into(), unix(message.sent_at()).into());
    fields.insert("expires_at".into(), unix(message.expires_at()).into());
    match message {
        SignalMessage::Presence {
            state, package_id, ..
        } => {
            fields.insert("state".into(), json!(state));
            if let Some(package) = package_id {
                fields.insert("package".into(), package.as_str().into());
            }
        }
        SignalMessage::Invite {
            package_id,
            package_version,
            note,
            ..
        } => {
            fields.insert("package".into(), package_id.as_str().into());
            fields.insert("package_version".into(), package_version.as_str().into());
            fields.insert("has_note".into(), note.is_some().into());
        }
        SignalMessage::InviteResponse { accept, .. } => {
            fields.insert("accept".into(), (*accept).into());
        }
        SignalMessage::Session { descriptor, .. } => {
            fields.insert("session".into(), descriptor.session_id.as_str().into());
            fields.insert("package".into(), descriptor.package_id.as_str().into());
            fields.extend(join_fields(&descriptor.join));
        }
        SignalMessage::Revoke { reason, .. } => {
            fields.insert("has_reason".into(), reason.is_some().into());
        }
    }
    fields
}

/// Join details without their secret: a game link's value and a port lobby's
/// admission code are never copied.
pub(crate) fn join_fields(join: &Join) -> Map<String, Value> {
    let mut fields = Map::new();
    match join {
        Join::GameLink { .. } => {
            fields.insert("join".into(), "game-link".into());
        }
        Join::Address { host, port } => {
            fields.insert("join".into(), "address".into());
            fields.insert("address".into(), format!("{host}:{port}").into());
        }
        Join::PortLobby {
            host,
            port,
            protocol,
            rev,
            prepared,
            ..
        } => {
            fields.insert("join".into(), "port-lobby".into());
            fields.insert("address".into(), format!("{host}:{port}").into());
            fields.insert("protocol".into(), (*protocol).into());
            fields.insert("rev".into(), rev.as_str().into());
            fields.insert("prepared".into(), short(prepared).into());
        }
    }
    fields
}

/// A relay monitor for a client builder: the logger reads `relay.status` from it.
pub(crate) fn monitor() -> Monitor {
    Monitor::new(256)
}

/// Spawns the logger of one SDK client (`client` = `social`, `signal`,
/// `courier`, `zap`, …): connection status changes from the client's monitor,
/// and every relay message the client receives (CLOSED with its verbatim
/// reason, NOTICE, OK, EOSE, EVENT ids and kinds). It holds no client handle and
/// ends when the client shuts down or is dropped; owners abort it on drop.
/// Returns `None` outside a Tokio runtime.
pub(crate) fn watch(client: &Client, label: &'static str) -> Option<JoinHandle<()>> {
    let runtime = tokio::runtime::Handle::try_current().ok()?;
    let mut notifications = client.notifications();
    let mut status = client.monitor().map(Monitor::subscribe);
    Some(runtime.spawn(async move {
        loop {
            tokio::select! {
                next = notifications.next() => match next {
                    Some(ClientNotification::Message { relay_url, message }) => {
                        incoming(label, &relay_url, &message);
                    }
                    Some(ClientNotification::Event { .. }) => {}
                    Some(ClientNotification::Shutdown) | None => break,
                },
                changed = async {
                    match status.as_mut() {
                        Some(receiver) => receiver.recv().await,
                        None => std::future::pending().await,
                    }
                } => match changed {
                    Ok(MonitorNotification::StatusChanged { relay_url, status }) => {
                        let status = status.to_string().to_ascii_lowercase();
                        let level = match status.as_str() {
                            "connected" | "disconnected" | "terminated" | "banned" | "sleeping" => Level::Info,
                            _ => Level::Debug,
                        };
                        rec(level, "relay.status", None, json!({
                            "url": url(relay_url.as_str()), "client": label, "status": status,
                        }));
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(missed)) => {
                        rec(Level::Debug, "relay.status", None, json!({
                            "client": label, "status": "lagged", "missed": missed,
                        }));
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => status = None,
                },
            }
        }
        rec(
            Level::Debug,
            "relay.client",
            None,
            json!({"client": label, "step": "shutdown"}),
        );
    }))
}

fn incoming(client: &'static str, relay: &RelayUrl, message: &RelayMessage<'_>) {
    let relay = relay.as_str();
    match message {
        RelayMessage::Event {
            subscription_id,
            event,
        } => {
            if !enabled(Level::Debug) {
                return;
            }
            note_event(relay, &subscription_id.to_string());
            rec(
                Level::Trace,
                "relay.event",
                None,
                json!({
                    "url": url(relay), "client": client, "sub": subscription_id.to_string(),
                    "event": short(&event.id.to_hex()), "kind": event.kind.as_u16(),
                    "author": key(&event.pubkey.to_hex()),
                    "created_at": unix(event.created_at.as_secs()),
                }),
            );
        }
        RelayMessage::EndOfStoredEvents(subscription_id) => {
            if !enabled(Level::Debug) {
                return;
            }
            let sub = subscription_id.to_string();
            let (started, events) = take_req(client, relay, &sub);
            rec(
                Level::Debug,
                "relay.eose",
                None,
                json!({
                    "url": url(relay), "client": client, "sub": sub,
                    "events": events, "ms": started.map(ms),
                }),
            );
        }
        RelayMessage::Closed {
            subscription_id,
            message,
        } => {
            let sub = subscription_id.to_string();
            take_req(client, relay, &sub);
            let level = if message.starts_with("auth-required:") {
                Level::Info
            } else {
                Level::Warn
            };
            rec(
                level,
                "relay.closed",
                None,
                json!({"url": url(relay), "client": client, "sub": sub, "reason": text(message)}),
            );
        }
        RelayMessage::Notice(notice) => rec(
            Level::Info,
            "relay.notice",
            None,
            json!({"url": url(relay), "client": client, "text": text(notice)}),
        ),
        RelayMessage::Ok {
            event_id,
            status,
            message,
        } => {
            let id = event_id.to_hex();
            let kind = take_sent_kind(&id);
            rec(
                if *status { Level::Debug } else { Level::Info },
                "relay.ok",
                None,
                json!({
                    "url": url(relay), "client": client, "event": short(&id), "kind": kind,
                    "accepted": status, "reason": text(message),
                }),
            );
        }
        _ => {}
    }
}

/// Owns one client's logger task: aborted when dropped; [`Logger::finish`]
/// lets it write its last records after the client shut down.
#[derive(Default)]
pub(crate) struct Logger(Mutex<Option<JoinHandle<()>>>);

impl Logger {
    pub(crate) fn start(client: &Client, label: &'static str) -> Self {
        Self(Mutex::new(watch(client, label)))
    }

    /// Call after the client's shutdown: waits up to a second for the logger to
    /// end on its own, then aborts it.
    pub(crate) async fn finish(&self) {
        let handle = self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(mut handle) = handle
            && tokio::time::timeout(std::time::Duration::from_secs(1), &mut handle)
                .await
                .is_err()
        {
            handle.abort();
        }
    }
}

impl Drop for Logger {
    fn drop(&mut self) {
        if let Some(handle) = self.0.lock().unwrap_or_else(|e| e.into_inner()).take() {
            handle.abort();
        }
    }
}

/// The name of a social event kind, for `relay.fetch`/`relay.publish` purposes.
pub(crate) fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Metadata => "profile",
        Kind::ContactList => "follows",
        Kind::RelayList => "relay-list",
        Kind::InboxRelays => "inbox-relays",
        Kind::GiftWrap => "gift-wrap",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_lose_user_info_query_and_fragment() {
        assert_eq!(url("wss://a:b@relay.test/x?y=1#z"), "wss://relay.test/x");
        assert_eq!(url("ws://127.0.0.1:7000"), "ws://127.0.0.1:7000");
        assert_eq!(url("ws://127.0.0.1:7000/"), "ws://127.0.0.1:7000");
    }

    #[test]
    fn codes_are_taken_only_from_stable_prefixes() {
        assert_eq!(code_of("SIGNAL_EXPIRED: gone"), "SIGNAL_EXPIRED");
        assert_eq!(code_of("rate-limited: slow"), "rate-limited: slow");
    }

    #[test]
    fn filters_are_summarised_without_full_keys() {
        let summary = crate::transport::diag_wire::filter_summary(&json!({
            "kinds": [1059], "#p": ["a".repeat(64)], "since": 0, "limit": 5
        }));
        assert_eq!(summary["p"], 1);
        assert_eq!(summary["p_keys"][0], "a".repeat(16));
        assert_eq!(summary["since"], "1970-01-01T00:00:00.000Z");
    }

    #[test]
    fn join_codes_and_notes_are_never_copied() {
        let message = SignalMessage::Invite {
            v: 1,
            id: "1".repeat(32),
            sent_at: 1,
            expires_at: 2,
            invite_id: "2".repeat(32),
            package_id: "pkg".into(),
            package_version: "1".into(),
            package_sha256: None,
            note: Some("secret note".into()),
        };
        let fields = Value::Object(message_fields(&message)).to_string();
        assert!(!fields.contains("secret note"));
        let join = Join::PortLobby {
            host: "10.0.0.2".into(),
            port: 7000,
            code: "join-code-secret".into(),
            protocol: 1,
            rev: "r".into(),
            prepared: "f".repeat(64),
        };
        let fields = Value::Object(join_fields(&join)).to_string();
        assert!(!fields.contains("join-code-secret"));
        assert!(fields.contains("10.0.0.2:7000"));
    }
}
