//! Wire-level NIP-42 state (S7.2), owned by the connection policy: each live
//! connection's latest challenge and armed answer, and the bounded per-relay
//! outcome book. A child of `transport`, so the transport tests compile it too.

use nostr::event::{Event, EventId};
use nostr::message::{ClientMessage, RelayMessage};
use nostr::nips::nip42;
use nostr::types::RelayUrl;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use tokio::sync::oneshot;

/// Longer challenges are never stored or answered (NIP-42 challenges are short nonces).
pub const MAX_AUTH_CHALLENGE_BYTES: usize = 512;
/// Outcomes kept per relay in [`RelayAuthReport::recent`].
pub const MAX_AUTH_RECORDS: usize = 8;
/// Relays kept in the report; the least recently updated one is dropped first.
pub const MAX_AUTH_RELAYS: usize = 64;
/// AUTH events written on one connection, whatever the relay asks.
pub const MAX_ANSWERS_PER_CONNECTION: u32 = 4;
const MAX_DETAIL_CHARS: usize = 140;
const MAX_OK_MESSAGE_BYTES: usize = 8_192;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AuthOutcome {
    /// A request needed sign-in, but the owner's key was not used: not a relay
    /// the player added, an identity that cannot answer, or no usable challenge.
    NotAnswered,
    /// A signed answer was stopped before it was written, because the relay's
    /// role or its connection changed after signing.
    Withdrawn,
    /// A signed answer was written to the relay.
    Sent,
    /// The relay accepted the answer (OK true).
    Accepted,
    /// The relay refused the answer (OK false), or did not reply in time.
    Refused,
    /// A challenge above [`MAX_AUTH_CHALLENGE_BYTES`]; ignored.
    Oversized,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthRecord {
    pub outcome: AuthOutcome,
    /// Plain detail, at most 140 characters, never key material.
    pub detail: Option<String>,
}

/// Bounded NIP-42 history for one relay since the service started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayAuthReport {
    pub url: String,
    /// The owner's key may answer this relay now.
    pub answerable: bool,
    /// Challenges received (saturating counts, like the others).
    pub challenges: u64,
    pub oversized: u64,
    pub not_answered: u64,
    pub withdrawn: u64,
    pub sent: u64,
    pub accepted: u64,
    pub refused: u64,
    /// The most recent outcomes, oldest first, at most [`MAX_AUTH_RECORDS`].
    pub recent: Vec<AuthRecord>,
}

struct BookEntry {
    report: RelayAuthReport,
    recent: VecDeque<AuthRecord>,
    touched: u64,
}

/// Per-relay outcomes, bounded in relays, records and detail length.
#[derive(Default)]
pub(crate) struct AuthBook {
    relays: HashMap<String, BookEntry>,
    clock: u64,
    /// The client this book belongs to, for diagnostics (`signal`, `social`, …).
    pub(crate) label: &'static str,
}

impl AuthBook {
    pub(crate) fn label(&self) -> &'static str {
        if self.label.is_empty() {
            "relay"
        } else {
            self.label
        }
    }

    fn entry(&mut self, url: &str) -> &mut BookEntry {
        self.clock += 1;
        if !self.relays.contains_key(url) && self.relays.len() >= MAX_AUTH_RELAYS {
            let oldest = self
                .relays
                .iter()
                .min_by_key(|(_, entry)| entry.touched)
                .map(|(url, _)| url.clone());
            if let Some(oldest) = oldest {
                self.relays.remove(&oldest);
            }
        }
        let clock = self.clock;
        let entry = self
            .relays
            .entry(url.to_owned())
            .or_insert_with(|| BookEntry {
                report: RelayAuthReport {
                    url: url.to_owned(),
                    answerable: false,
                    challenges: 0,
                    oversized: 0,
                    not_answered: 0,
                    withdrawn: 0,
                    sent: 0,
                    accepted: 0,
                    refused: 0,
                    recent: vec![],
                },
                recent: VecDeque::new(),
                touched: 0,
            });
        entry.touched = clock;
        entry
    }

    pub(crate) fn challenge(&mut self, url: &str) {
        super::diag_wire::auth(self.label(), url, "challenge", None);
        let report = &mut self.entry(url).report;
        report.challenges = report.challenges.saturating_add(1);
    }

    pub(crate) fn record(&mut self, url: &str, outcome: AuthOutcome, detail: Option<&str>) {
        let step = match outcome {
            AuthOutcome::NotAnswered => "not-answered",
            AuthOutcome::Withdrawn => "withdrawn",
            AuthOutcome::Sent => "sent",
            AuthOutcome::Accepted => "ok",
            AuthOutcome::Refused => "failed",
            AuthOutcome::Oversized => "oversized",
        };
        super::diag_wire::auth(self.label(), url, step, detail);
        let entry = self.entry(url);
        let report = &mut entry.report;
        let count = match outcome {
            AuthOutcome::NotAnswered => &mut report.not_answered,
            AuthOutcome::Withdrawn => &mut report.withdrawn,
            AuthOutcome::Sent => &mut report.sent,
            AuthOutcome::Accepted => &mut report.accepted,
            AuthOutcome::Refused => &mut report.refused,
            AuthOutcome::Oversized => &mut report.oversized,
        };
        *count = count.saturating_add(1);
        if entry.recent.len() == MAX_AUTH_RECORDS {
            entry.recent.pop_front();
        }
        entry.recent.push_back(AuthRecord {
            outcome,
            detail: detail.map(|text| {
                text.chars()
                    .filter(|c| !c.is_control())
                    .take(MAX_DETAIL_CHARS)
                    .collect()
            }),
        });
    }

    pub(crate) fn report(&self, answerable: impl Fn(&str) -> bool) -> Vec<RelayAuthReport> {
        let mut reports: Vec<_> = self
            .relays
            .values()
            .map(|entry| RelayAuthReport {
                answerable: answerable(&entry.report.url),
                recent: entry.recent.iter().cloned().collect(),
                ..entry.report.clone()
            })
            .collect();
        reports.sort_by(|a, b| a.url.cmp(&b.url));
        reports
    }
}

pub(crate) enum AuthReply {
    Accepted,
    Refused,
    Withdrawn,
}

pub(crate) struct Armed {
    id: EventId,
    challenge: String,
    reply: oneshot::Sender<AuthReply>,
}

/// NIP-42 state of one live connection. Lock order: policy state, socket half,
/// then this record.
pub(crate) struct ConnectionAuth {
    pub(crate) id: u64,
    /// Report key: the normalized relay URL.
    pub(crate) key: String,
    challenge: Option<String>,
    /// Challenge of the last AUTH written here, and whether the relay accepted it.
    answered: Option<(String, bool)>,
    answers: u32,
    pending: Option<Armed>,
    awaiting: Option<Armed>,
    /// An AUTH event has been written on this connection: it carries the identity.
    pub(crate) revealed: bool,
    pub(crate) closed: bool,
    /// S7.2a: the relay was not the player's own when this connection opened, or
    /// stopped being it since. Requests made in that other role (discovery, a
    /// default, one send) are on this connection, so it never carries AUTH, even
    /// if the relay becomes the player's own later. Never cleared.
    other_role: bool,
}

pub(crate) enum Begin {
    Answer { connection: u64, challenge: String },
    SignedIn,
    Refused,
    Declined,
}

impl ConnectionAuth {
    /// `own`: the relay is the player's own at the moment the connection opens.
    pub(crate) fn new(id: u64, key: String, own: bool) -> Self {
        Self {
            id,
            key,
            challenge: None,
            answered: None,
            answers: 0,
            pending: None,
            awaiting: None,
            revealed: false,
            closed: false,
            other_role: !own,
        }
    }

    /// The relay is not the player's own now. Permanent for this connection.
    pub(crate) fn mark_other_role(&mut self) {
        self.other_role = true;
    }

    pub(crate) fn other_role(&self) -> bool {
        self.other_role
    }

    /// Relay-to-client text. Only AUTH challenges and the OK for an awaited
    /// answer are parsed; every message still reaches the SDK unchanged.
    pub(crate) fn observe(&mut self, text: &str, book: &mut AuthBook) {
        match message_type(text) {
            Some("AUTH") => {
                let challenge = if text.len() > MAX_AUTH_CHALLENGE_BYTES + 64 {
                    None
                } else {
                    match RelayMessage::from_json(text) {
                        Ok(RelayMessage::Auth { challenge }) => Some(challenge.into_owned()),
                        _ => return,
                    }
                };
                book.challenge(&self.key);
                match challenge {
                    Some(challenge) if challenge.len() <= MAX_AUTH_CHALLENGE_BYTES => {
                        self.challenge = Some(challenge);
                    }
                    _ => book.record(&self.key, AuthOutcome::Oversized, None),
                }
            }
            Some("OK") if text.len() <= MAX_OK_MESSAGE_BYTES => {
                let Some(armed) = &self.awaiting else { return };
                if !text.contains(&armed.id.to_hex()) {
                    return;
                }
                let Ok(RelayMessage::Ok {
                    event_id,
                    status,
                    message,
                }) = RelayMessage::from_json(text)
                else {
                    return;
                };
                if event_id != armed.id {
                    return;
                }
                let Some(armed) = self.awaiting.take() else {
                    return;
                };
                if status {
                    self.answered = Some((armed.challenge, true));
                    book.record(&self.key, AuthOutcome::Accepted, None);
                    let _ = armed.reply.send(AuthReply::Accepted);
                } else {
                    book.record(&self.key, AuthOutcome::Refused, Some(&message));
                    let _ = armed.reply.send(AuthReply::Refused);
                }
            }
            _ => {}
        }
    }

    /// Client-to-relay AUTH text: true only for the answer armed for this very
    /// connection and its latest challenge, while the relay is answerable.
    pub(crate) fn admit(
        &mut self,
        text: &str,
        relay: &str,
        answerable: bool,
        book: &mut AuthBook,
    ) -> bool {
        let event = match ClientMessage::from_json(text) {
            Ok(ClientMessage::Auth(event)) => Some(event.into_owned()),
            _ => None,
        };
        let armed = self.pending.take();
        let valid = match (&event, &armed) {
            (Some(event), Some(armed)) => {
                !self.closed
                    && answerable
                    && !self.other_role
                    && self.answers < MAX_ANSWERS_PER_CONNECTION
                    && armed.id == event.id
                    && self.challenge.as_deref() == Some(armed.challenge.as_str())
                    && RelayUrl::parse(relay)
                        .is_ok_and(|url| nip42::is_valid_auth_event(event, &url, &armed.challenge))
                    && event.verify().is_ok()
            }
            _ => false,
        };
        if !valid {
            book.record(&self.key, AuthOutcome::Withdrawn, None);
            if let Some(armed) = armed {
                let _ = armed.reply.send(AuthReply::Withdrawn);
            }
            return false;
        }
        let Some(armed) = armed else { return false };
        self.revealed = true;
        self.answers += 1;
        self.answered = Some((armed.challenge.clone(), false));
        book.record(&self.key, AuthOutcome::Sent, None);
        self.awaiting = Some(armed);
        true
    }

    pub(crate) fn begin(&self, book: &mut AuthBook) -> Begin {
        if self.closed || self.pending.is_some() || self.awaiting.is_some() {
            return Begin::Declined;
        }
        if self.other_role {
            book.record(
                &self.key,
                AuthOutcome::NotAnswered,
                Some("This connection was opened before the relay was yours."),
            );
            return Begin::Declined;
        }
        let Some(challenge) = &self.challenge else {
            book.record(
                &self.key,
                AuthOutcome::NotAnswered,
                Some("The relay sent no usable challenge."),
            );
            return Begin::Declined;
        };
        match &self.answered {
            Some((answered, true)) if answered == challenge => return Begin::SignedIn,
            Some((answered, false)) if answered == challenge => return Begin::Refused,
            _ => {}
        }
        if self.answers >= MAX_ANSWERS_PER_CONNECTION {
            book.record(
                &self.key,
                AuthOutcome::NotAnswered,
                Some("Too many sign-in requests on this connection."),
            );
            return Begin::Refused;
        }
        Begin::Answer {
            connection: self.id,
            challenge: challenge.clone(),
        }
    }

    /// Arms one signed answer; the transport still checks it when it is written.
    pub(crate) fn arm(
        &mut self,
        event: &Event,
        challenge: String,
        reply: oneshot::Sender<AuthReply>,
        book: &mut AuthBook,
    ) -> bool {
        if self.closed
            || self.other_role
            || self.pending.is_some()
            || self.awaiting.is_some()
            || self.challenge.as_deref() != Some(challenge.as_str())
        {
            book.record(&self.key, AuthOutcome::Withdrawn, None);
            return false;
        }
        self.pending = Some(Armed {
            id: event.id,
            challenge,
            reply,
        });
        true
    }

    /// The caller stopped waiting (timeout, send failure, closed connection).
    pub(crate) fn abandon(&mut self, id: EventId, book: &mut AuthBook) {
        if self.pending.as_ref().is_some_and(|armed| armed.id == id) {
            self.pending = None;
            book.record(&self.key, AuthOutcome::Withdrawn, None);
        }
        if self.awaiting.as_ref().is_some_and(|armed| armed.id == id) {
            self.awaiting = None;
            book.record(
                &self.key,
                AuthOutcome::Refused,
                Some("The relay did not reply to sign-in."),
            );
        }
    }

    /// The connection ends or loses its role; no armed answer may be written.
    pub(crate) fn close(&mut self, book: &mut AuthBook) {
        self.closed = true;
        self.withdraw(book);
        if self.awaiting.take().is_some() {
            book.record(
                &self.key,
                AuthOutcome::Refused,
                Some("The connection closed before the relay replied."),
            );
        }
    }

    pub(crate) fn withdraw(&mut self, book: &mut AuthBook) {
        if let Some(armed) = self.pending.take() {
            book.record(&self.key, AuthOutcome::Withdrawn, None);
            let _ = armed.reply.send(AuthReply::Withdrawn);
        }
    }
}

/// The NIP-01 message type, read from at most the first 16 bytes of the label.
pub(crate) fn message_type(text: &str) -> Option<&str> {
    let rest = text
        .trim_start()
        .strip_prefix('[')?
        .trim_start()
        .strip_prefix('"')?;
    let end = rest.as_bytes().iter().take(16).position(|b| *b == b'"')?;
    Some(&rest[..end])
}

/// The report's name for a relay: its URL without the slash of an empty path.
/// A slash that ends a path stays: `/a` and `/a/` are different relays.
pub(crate) fn report_key(url: &str) -> String {
    match url.strip_suffix('/') {
        Some(rest)
            if rest
                .split_once("://")
                .is_some_and(|(_, after)| !after.contains('/')) =>
        {
            rest.to_owned()
        }
        _ => url.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_type_reads_only_the_label() {
        assert_eq!(message_type(r#"["AUTH","c"]"#), Some("AUTH"));
        assert_eq!(message_type(" [ \"OK\" ,\"x\"]"), Some("OK"));
        assert_eq!(message_type(r#"["EVENT"#), None);
        assert_eq!(message_type(&format!("[\"{}\"]", "A".repeat(40))), None);
        assert_eq!(message_type("{}"), None);
    }

    #[test]
    fn report_key_drops_only_the_root_slash() {
        for (url, key) in [
            ("wss://r.example/", "wss://r.example"),
            ("wss://r.example", "wss://r.example"),
            ("ws://127.0.0.1:7/", "ws://127.0.0.1:7"),
            ("wss://r.example/a", "wss://r.example/a"),
            // Another relay than `/a`: its report must not be merged into it.
            ("wss://r.example/a/", "wss://r.example/a/"),
            ("wss://r.example/a/b/", "wss://r.example/a/b/"),
        ] {
            assert_eq!(report_key(url), key);
        }
    }

    #[test]
    fn admit_refuses_an_armed_answer_while_the_relay_is_not_answerable() {
        use nostr::event::{FinalizeEvent, IntoEventBuilder};
        let keys = nostr::key::Keys::generate();
        let relay = "wss://r.example/";
        let event = nip42::ClientAuthentication::new("c1", RelayUrl::parse(relay).unwrap())
            .into_event_builder()
            .finalize(&keys)
            .unwrap();
        let text = ClientMessage::Auth(std::borrow::Cow::Borrowed(&event)).as_json();
        for answerable in [false, true] {
            let mut book = AuthBook::default();
            let mut connection = ConnectionAuth::new(1, "wss://r.example".into(), true);
            connection.observe(r#"["AUTH","c1"]"#, &mut book);
            let (reply, mut replied) = oneshot::channel();
            assert!(connection.arm(&event, "c1".into(), reply, &mut book));
            // Second layer: even an armed answer is refused at write time.
            assert_eq!(
                connection.admit(&text, relay, answerable, &mut book),
                answerable
            );
            assert_eq!(connection.revealed, answerable);
            assert_eq!(
                matches!(replied.try_recv(), Ok(AuthReply::Withdrawn)),
                !answerable
            );
        }
    }

    /// S7.2a rule 5, at the write gate itself. An answer was armed while the
    /// relay was the player's own; the relay then stopped being it, which marks
    /// the connection for good. Even if the relay is answerable again when the
    /// AUTH reaches the socket, and nothing withdrew the armed answer, the
    /// gate refuses it: nothing is written and the connection stays unrevealed.
    #[test]
    fn admit_refuses_an_armed_answer_on_a_connection_from_another_role() {
        use nostr::event::{FinalizeEvent, IntoEventBuilder};
        let keys = nostr::key::Keys::generate();
        let relay = "wss://r.example/";
        let event = nip42::ClientAuthentication::new("c1", RelayUrl::parse(relay).unwrap())
            .into_event_builder()
            .finalize(&keys)
            .unwrap();
        let text = ClientMessage::Auth(std::borrow::Cow::Borrowed(&event)).as_json();
        for other_role in [false, true] {
            let mut book = AuthBook::default();
            let mut connection = ConnectionAuth::new(1, "wss://r.example".into(), true);
            connection.observe(r#"["AUTH","c1"]"#, &mut book);
            let (reply, mut replied) = oneshot::channel();
            assert!(connection.arm(&event, "c1".into(), reply, &mut book));
            if other_role {
                connection.mark_other_role();
            }
            assert_eq!(connection.admit(&text, relay, true, &mut book), !other_role);
            assert_eq!(connection.revealed, !other_role);
            assert_eq!(
                matches!(replied.try_recv(), Ok(AuthReply::Withdrawn)),
                other_role
            );
            let report = &book.report(|_| true)[0];
            assert_eq!(
                (report.sent, report.withdrawn),
                if other_role { (0, 1) } else { (1, 0) }
            );
        }
    }

    #[test]
    fn book_bounds_relays_records_counts_and_detail() {
        let mut book = AuthBook::default();
        for index in 0..(MAX_AUTH_RELAYS + 10) {
            book.challenge(&format!("wss://r{index}.example"));
        }
        assert_eq!(book.report(|_| false).len(), MAX_AUTH_RELAYS);
        // The oldest relays were dropped first.
        assert!(
            !book
                .report(|_| false)
                .iter()
                .any(|report| report.url == "wss://r0.example")
        );
        for _ in 0..1000 {
            book.record(
                "wss://r70.example",
                AuthOutcome::Refused,
                Some(&"x\n".repeat(500)),
            );
        }
        let report = book
            .report(|url| url == "wss://r70.example")
            .into_iter()
            .find(|report| report.url == "wss://r70.example")
            .unwrap();
        assert!(report.answerable);
        assert_eq!(report.refused, 1000);
        assert_eq!(report.recent.len(), MAX_AUTH_RECORDS);
        for record in report.recent {
            let detail = record.detail.unwrap();
            assert_eq!(detail.chars().count(), MAX_DETAIL_CHARS);
            assert!(!detail.contains('\n'));
        }
    }

    #[test]
    fn huge_and_endless_challenges_keep_one_bounded_challenge() {
        let mut book = AuthBook::default();
        let mut connection = ConnectionAuth::new(1, "wss://r.example".into(), true);
        connection.observe(
            &format!(r#"["AUTH","{}"]"#, "x".repeat(MAX_AUTH_CHALLENGE_BYTES + 1)),
            &mut book,
        );
        connection.observe(&format!(r#"["AUTH","{}"]"#, "y".repeat(1 << 20)), &mut book);
        assert!(connection.challenge.is_none());
        for index in 0..10_000 {
            connection.observe(&format!(r#"["AUTH","c{index}"]"#), &mut book);
        }
        assert_eq!(connection.challenge.as_deref(), Some("c9999"));
        let report = &book.report(|_| false)[0];
        assert_eq!(report.challenges, 10_002);
        assert_eq!(report.oversized, 2);
        assert!(report.recent.len() <= MAX_AUTH_RECORDS);
    }
}
