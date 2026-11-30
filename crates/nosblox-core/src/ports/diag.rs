//! Field helpers for the port and session diagnostics records
//! (docs/design/diagnostics.md 4.7). Every record is built field by field: no
//! `Serialize` struct of this module tree goes into a record, because the invite,
//! the join request and the session plan hold the join code or the shutdown token.

use super::session::{SessionKind, SessionPlan};
use crate::Error;
use serde_json::{Value, json};
use std::time::Instant;

/// `{"code","error"}` of a refusal or failure; the text is clipped and cleaned.
pub(crate) fn error(error: &Error) -> Value {
    json!({"code": error.code, "error": nosblox_diag::text(&error.message)})
}

/// Milliseconds since `start`.
pub(crate) fn ms(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// The first 16 characters of a digest (`prepared`, `rev` stay recognisable).
pub(crate) fn short(value: &str) -> String {
    value.chars().take(16).collect()
}

pub(crate) fn kind(kind: SessionKind) -> &'static str {
    match kind {
        SessionKind::Play => "play",
        SessionKind::LobbyHost => "host",
        SessionKind::Joiner => "join",
    }
}

/// A session's correlation ID: the invite it joins, else the session ID.
pub(crate) fn corr(plan: &SessionPlan) -> &str {
    plan.join
        .as_ref()
        .and_then(|join| join.invite_id.as_deref())
        .unwrap_or(&plan.session_id)
}

/// Writes `fields` plus `session` under `ev` at `level`, correlated to `plan`.
pub(crate) fn session(level: nosblox_diag::Level, ev: &str, plan: &SessionPlan, fields: Value) {
    if !nosblox_diag::enabled(level) {
        return;
    }
    let mut fields = match fields {
        Value::Object(map) => map,
        _ => serde_json::Map::new(),
    };
    fields.insert("session".into(), plan.session_id.clone().into());
    fields.insert("kind".into(), kind(plan.kind).into());
    nosblox_diag::record(level, ev, Some(corr(plan)), None, Value::Object(fields));
}
