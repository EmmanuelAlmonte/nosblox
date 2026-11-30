//! Wire-level diagnostics of the policy transport (docs/design/diagnostics.md
//! 4.2): REQ and EVENT frames before they are written, socket outcomes and
//! NIP-42 steps. Part of `transport` so the transport stays self-contained;
//! the crate's relay loggers (`crate::diag`) read the bookkeeping kept here to
//! give EOSE its duration and OK its event kind. Nothing here takes a secret:
//! filters are summarised as counts and shortened keys, never content.

use nosblox_diag::{Level, enabled, key, record, text, unix};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

/// A relay URL without user info, query or fragment (validated relay URLs
/// have none; this also covers URLs the SDK hands back).
pub(crate) fn url(value: &str) -> String {
    let value = value.split(['?', '#']).next().unwrap_or_default();
    match value.split_once("://") {
        Some((scheme, rest)) => {
            let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
            let authority = authority.rsplit('@').next().unwrap_or(authority);
            let path = if path == "/" { "" } else { path };
            format!("{scheme}://{authority}{path}")
        }
        None => text(value),
    }
}

/// The first 16 hex characters of an event or wrap ID.
pub(crate) fn short(id: &str) -> String {
    id.chars().take(16).collect()
}

pub(crate) fn ms(started: Instant) -> u64 {
    started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
}

/// A REQ filter as counts and shortened keys (debug detail), never content.
pub(crate) fn filter_summary(filter: &Value) -> Value {
    let Some(filter) = filter.as_object() else {
        return Value::Null;
    };
    let keys = |values: &[Value]| -> Value {
        values
            .iter()
            .take(8)
            .filter_map(Value::as_str)
            .map(|k| Value::String(key(k)))
            .collect()
    };
    let mut out = Map::new();
    for (name, value) in filter {
        match (name.as_str(), value) {
            ("kinds", Value::Array(kinds)) => {
                out.insert("kinds".into(), Value::Array(kinds.clone()));
            }
            ("authors", Value::Array(values)) => {
                out.insert("authors".into(), values.len().into());
                out.insert("author_keys".into(), keys(values));
            }
            ("#p", Value::Array(values)) => {
                out.insert("p".into(), values.len().into());
                out.insert("p_keys".into(), keys(values));
            }
            ("ids", Value::Array(ids)) => {
                out.insert("ids".into(), ids.len().into());
            }
            ("since" | "until", Value::Number(secs)) => {
                if let Some(secs) = secs.as_u64() {
                    out.insert(name.clone(), unix(secs).into());
                }
            }
            ("limit", limit) => {
                out.insert("limit".into(), limit.clone());
            }
            (tag, Value::Array(values)) if tag.starts_with('#') => {
                out.insert(tag.into(), values.len().into());
            }
            _ => {}
        }
    }
    Value::Object(out)
}

const MAX_TRACKED: usize = 1024;

/// One spelling per relay for the bookkeeping keys (the SDK and the socket
/// layer differ in a trailing slash).
fn relay_key(relay: &str) -> String {
    relay.trim_end_matches('/').to_owned()
}

#[derive(Default)]
struct Tracked {
    /// (client, url, sub) -> when the REQ was written.
    reqs: HashMap<(&'static str, String, String), Instant>,
    /// (url, sub) -> events seen since the REQ.
    events: HashMap<(String, String), u64>,
    /// event id (hex) -> kind, for OK records.
    sent: HashMap<String, u16>,
}

static TRACKED: Mutex<Option<Tracked>> = Mutex::new(None);

fn tracked() -> MutexGuard<'static, Option<Tracked>> {
    TRACKED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn bounded<K, V>(map: &mut HashMap<K, V>) {
    if map.len() >= MAX_TRACKED {
        map.clear();
    }
}

/// Client-to-relay text, seen by the policy transport before it is written.
/// Only REQ (debug: subscription and filter summary), CLOSE (debug) and EVENT
/// (its kind, kept for the relay's OK) are read.
pub(crate) fn outgoing(client: &'static str, relay: &str, frame: &str) {
    if !enabled(Level::Debug) {
        return;
    }
    let kind = super::wire::message_type(frame);
    if !matches!(kind, Some("REQ" | "EVENT" | "CLOSE")) {
        return;
    }
    let Ok(Value::Array(parts)) = serde_json::from_str::<Value>(frame) else {
        return;
    };
    let sub = parts.get(1).and_then(Value::as_str).unwrap_or_default();
    match kind {
        Some("REQ") => {
            let filters: Vec<Value> = parts.iter().skip(2).map(filter_summary).collect();
            {
                let mut guard = tracked();
                let tracked = guard.get_or_insert_with(Tracked::default);
                bounded(&mut tracked.reqs);
                bounded(&mut tracked.events);
                tracked
                    .reqs
                    .insert((client, relay_key(relay), sub.to_owned()), Instant::now());
                tracked.events.insert((relay_key(relay), sub.to_owned()), 0);
            }
            record(
                Level::Debug,
                "relay.req",
                None,
                None,
                json!({"url": url(relay), "client": client, "sub": sub, "filter": filters}),
            );
        }
        Some("CLOSE") => record(
            Level::Debug,
            "relay.unsubscribe",
            None,
            None,
            json!({"url": url(relay), "client": client, "sub": sub}),
        ),
        _ => {
            let event = parts.get(1);
            let id = event
                .and_then(|e| e.get("id"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            let kind = event
                .and_then(|e| e.get("kind"))
                .and_then(Value::as_u64)
                .unwrap_or_default();
            let mut guard = tracked();
            let tracked = guard.get_or_insert_with(Tracked::default);
            bounded(&mut tracked.sent);
            tracked
                .sent
                .insert(id.to_owned(), u16::try_from(kind).unwrap_or(u16::MAX));
        }
    }
}

/// One more event delivered on a tracked subscription.
pub(crate) fn note_event(relay: &str, sub: &str) {
    if let Some(tracked) = tracked().as_mut()
        && let Some(count) = tracked.events.get_mut(&(relay_key(relay), sub.to_owned()))
    {
        *count = count.saturating_add(1);
    }
}

/// When a subscription's REQ was written and how many events it saw; forgets it.
pub(crate) fn take_req(
    client: &'static str,
    relay: &str,
    sub: &str,
) -> (Option<Instant>, Option<u64>) {
    let mut guard = tracked();
    let Some(tracked) = guard.as_mut() else {
        return (None, None);
    };
    (
        tracked
            .reqs
            .remove(&(client, relay_key(relay), sub.to_owned())),
        tracked.events.remove(&(relay_key(relay), sub.to_owned())),
    )
}

/// The kind of an event this process wrote, forgotten once its OK arrives.
pub(crate) fn take_sent_kind(id: &str) -> Option<u16> {
    tracked()
        .as_mut()
        .and_then(|tracked| tracked.sent.remove(id))
}

/// A socket attempt's outcome, from the policy transport.
pub(crate) fn connected(client: &'static str, relay: &str, started: Instant, error: Option<&str>) {
    match error {
        None => record(
            Level::Debug,
            "relay.status",
            None,
            None,
            json!({"url": url(relay), "client": client, "status": "socket-open", "ms": ms(started)}),
        ),
        Some(error) => record(
            Level::Info,
            "relay.status",
            None,
            None,
            json!({"url": url(relay), "client": client, "status": "connect-failed",
                   "error": text(error), "ms": ms(started)}),
        ),
    }
}

/// A NIP-42 step, from the connection policy's sign-in book.
pub(crate) fn auth(client: &'static str, relay: &str, step: &str, error: Option<&str>) {
    let level = match step {
        "challenge" | "sent" => Level::Debug,
        "failed" | "oversized" => Level::Warn,
        _ => Level::Info,
    };
    let mut fields = json!({"url": url(relay), "client": client, "step": step});
    if let Some(error) = error {
        fields["error"] = text(error).into();
    }
    record(level, "relay.auth", None, None, fields);
}
