//! NIP-42 AUTH (S7.2): answered with the owner's key only on relays the player
//! added, and only when a request needs it. The transport records each
//! connection's latest challenge and refuses every AUTH write that the policy
//! did not arm for that exact connection, challenge and relay at that moment.
//! Signing goes through [`sign_in_event`] only: kind 22242, this relay URL and
//! this challenge. There is no generic signing path.

use crate::transport::ConnectionPolicy;
pub use crate::transport::wire::{
    AuthOutcome, AuthRecord, MAX_AUTH_CHALLENGE_BYTES, MAX_AUTH_RECORDS, MAX_AUTH_RELAYS,
    RelayAuthReport,
};
use crate::transport::wire::{AuthReply, Begin, report_key};
use nostr::event::{Event, FinalizeEvent, IntoEventBuilder};
use nostr::key::Keys;
use nostr::message::ClientMessage;
use nostr::nips::nip42::ClientAuthentication;
use nostr::types::RelayUrl;
use nostr_sdk::client::{Client, SendEventOutput};
use nostr_sdk::relay::Relay;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::oneshot;

/// The only NIP-42 signing operation: kind 22242 for this relay and challenge.
pub(crate) fn sign_in_event(keys: &Keys, relay: &RelayUrl, challenge: &str) -> Option<Event> {
    ClientAuthentication::new(challenge, relay.clone())
        .into_event_builder()
        .finalize(keys)
        .ok()
}

/// Publishes to one relay; signs in once if the relay requires it (S7.2).
pub(crate) async fn send_with_sign_in(
    client: &Client,
    relay: &Relay,
    auth: &RelayAuth,
    event: &Event,
    url: &str,
    timeout: std::time::Duration,
) -> std::result::Result<SendEventOutput, String> {
    let send = || async {
        client
            .send_event(event)
            .to([url])
            .ok_timeout(timeout)
            .authentication_timeout(timeout)
            .await
            .map_err(|e| e.to_string())
    };
    let wants_sign_in = |output: &SendEventOutput| {
        output.success.is_empty() && output.failed.values().any(|error| needs_sign_in(error))
    };
    let output = send().await?;
    if !wants_sign_in(&output) {
        return Ok(output);
    }
    auth.sign_in(relay).await?;
    let output = send().await?;
    if wants_sign_in(&output) {
        return Err(SIGN_IN_REFUSED.into());
    }
    Ok(output)
}

/// Publishes to one relay and never signs in (S7.2a): the route for a gift wrap
/// to any relay that is not one of the player's private write relays. A relay
/// that requires sign-in fails with the sign-in text; no AUTH is begun.
pub(crate) async fn send_without_sign_in(
    client: &Client,
    event: &Event,
    url: &str,
    timeout: std::time::Duration,
) -> std::result::Result<SendEventOutput, String> {
    let output = client
        .send_event(event)
        .to([url])
        .ok_timeout(timeout)
        .authentication_timeout(timeout)
        .await
        .map_err(|e| e.to_string())?;
    if output.success.is_empty() && output.failed.values().any(|error| needs_sign_in(error)) {
        return Err(SIGN_IN_REQUIRED.into());
    }
    Ok(output)
}

/// Per-relay failure texts, in `SocialError`'s `CODE: message` form. REQUIRED means
/// no sign-in was sent; REFUSED means the player's key was sent (S8.1 wave 2).
pub(crate) const SIGN_IN_REQUIRED: &str = "RELAY_AUTH_REQUIRED: This relay requires sign-in.";
pub(crate) const SIGN_IN_REFUSED: &str =
    "RELAY_AUTH_REFUSED: nosblox signed in to this relay; it did not accept the sign-in.";

/// A per-relay failure text from a sign-in, either kind.
pub(crate) fn is_sign_in_failure(error: &str) -> bool {
    error.starts_with("RELAY_AUTH_REQUIRED:") || error.starts_with("RELAY_AUTH_REFUSED:")
}

/// The operation's error when every relay failed on sign-in, so the player is not
/// told that no relay answered (S8.1 wave 2). None when any failure had another cause.
pub(crate) fn every_relay_needs_sign_in<'a>(
    errors: impl Iterator<Item = &'a str>,
) -> Option<crate::SocialError> {
    let errors: Vec<&str> = errors.collect();
    (!errors.is_empty() && errors.iter().all(|error| is_sign_in_failure(error))).then(|| {
        crate::SocialError::new(
            crate::ErrorCode::RelayAuthRequired,
            "Every relay needs a sign-in that did not succeed. Settings shows each relay's reason.",
        )
    })
}

/// Per-relay failure text when the relay answered but refuses this account:
/// NIP-01 `restricted:` or `blocked:`, for example a whitelist that lacks the
/// player's key. The relay's own wording is not kept.
pub(crate) const ACCOUNT_REFUSED: &str =
    "RELAY_RESTRICTED: This relay does not accept this account.";

/// A CLOSED or OK reason with NIP-01's `restricted:` or `blocked:` prefix, or
/// the [`ACCOUNT_REFUSED`] text. Matched like [`needs_sign_in`]: leading, or
/// after an SDK's `...: ` wrapper.
pub(crate) fn refuses_account(reason: &str) -> bool {
    let reason = reason.trim_start();
    ["restricted:", "blocked:", "RELAY_RESTRICTED:"]
        .iter()
        .any(|prefix| reason.starts_with(prefix))
        || reason.contains(": restricted:")
        || reason.contains(": blocked:")
}

/// The operation's error when no relay accepted or answered a request, or None
/// for the caller's own "unreachable" or "not accepted" error.
///
/// - Every failure is a sign-in failure: [`every_relay_needs_sign_in`].
/// - Otherwise, any relay refused the account (`restricted:`/`blocked:`):
///   `RELAY_RESTRICTED`, even when other relays timed out or asked for a
///   sign-in, because that refusal is the one the player can act on.
/// - Otherwise, any relay answered `rate-limited:`: `RELAY_RATE_LIMITED`. The
///   relay is up and busy; nosblox backs off and tries again.
/// - Otherwise None: a real connection failure.
pub(crate) fn every_relay_refused<'a>(
    errors: impl Iterator<Item = &'a str>,
) -> Option<crate::SocialError> {
    let errors: Vec<&str> = errors.collect();
    every_relay_needs_sign_in(errors.iter().copied())
        .or_else(|| {
            errors.iter().any(|error| refuses_account(error)).then(|| {
                crate::SocialError::new(
                    crate::ErrorCode::RelayRestricted,
                    "A relay answered but does not accept this account. Ask the relay's owner to add your public key. Settings shows each relay's reason.",
                )
            })
        })
        .or_else(|| {
            errors
                .iter()
                .any(|error| crate::busy::is_rate_limited(error))
                .then(rate_limited_error)
        })
}

/// The operation's error when a relay asked nosblox to slow down.
pub(crate) fn rate_limited_error() -> crate::SocialError {
    crate::SocialError::new(
        crate::ErrorCode::RelayRateLimited,
        "Your relay is busy right now; nosblox will retry.",
    )
}

/// A CLOSED or OK reason with NIP-01's machine-readable `auth-required:` prefix.
pub(crate) fn needs_sign_in(reason: &str) -> bool {
    reason.trim_start().starts_with("auth-required:") || reason.contains(": auth-required:")
}

/// Answers sign-in requests for one client. Only local-key identities get keys;
/// remote-signer and watch-only identities never answer.
#[derive(Clone)]
pub(crate) struct RelayAuth {
    keys: Option<Keys>,
    policy: ConnectionPolicy,
    timeout: Duration,
    locks: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
}

impl RelayAuth {
    /// `timeout` is the caller's per-relay request timeout. The wait for the
    /// relay's reply to a sign-in is half of it, so a relay that never replies
    /// is reported as refusing the sign-in before the request's own timeout
    /// ends (S8.1 A5); the request then still has time to say so.
    pub(crate) fn new(keys: Option<Keys>, policy: ConnectionPolicy, timeout: Duration) -> Self {
        Self {
            keys,
            policy,
            timeout: timeout / 2,
            locks: Arc::default(),
        }
    }

    pub(crate) fn can_answer(&self) -> bool {
        self.keys.is_some()
    }

    /// Whether `sign_in` may write an AUTH to this relay at all now: a local
    /// key and a relay that is the player's own. No network.
    pub(crate) fn may_answer(&self, relay: &Relay) -> bool {
        self.can_answer() && self.policy.is_answerable(relay.url().as_str())
    }

    /// Records in the relay's report why a request there was not signed in.
    pub(crate) fn note_not_answered(&self, url: &str, detail: &str) {
        self.policy
            .note(&report_key(url), AuthOutcome::NotAnswered, detail);
    }

    /// The relay's newest live connection, to sign in at most once on each.
    pub(crate) fn connection(&self, relay: &Relay) -> Option<u64> {
        self.policy.newest_connection(relay.url().as_str())
    }

    /// Signs in on the relay's current connection if, and only if, the owner
    /// may answer it now. Err is the per-relay failure text. `SIGN_IN_REQUIRED`
    /// is returned only when this call wrote no AUTH; `SIGN_IN_REFUSED` when an
    /// AUTH is on the connection and was not accepted. Presence relies on that
    /// difference (S7.2a rule 4): keep it when adding a return.
    pub(crate) async fn sign_in(&self, relay: &Relay) -> std::result::Result<(), &'static str> {
        let url = relay.url();
        let key = report_key(url.as_str());
        let Some(keys) = &self.keys else {
            self.policy.note(
                &key,
                AuthOutcome::NotAnswered,
                "This identity cannot sign in to relays.",
            );
            return Err(SIGN_IN_REQUIRED);
        };
        if !self.policy.is_answerable(url.as_str()) {
            self.policy
                .note(&key, AuthOutcome::NotAnswered, "Not a relay you added.");
            return Err(SIGN_IN_REQUIRED);
        }
        let lock = {
            let mut locks = self.locks.lock().unwrap_or_else(|e| e.into_inner());
            if locks.len() >= MAX_AUTH_RELAYS {
                locks.retain(|_, lock| Arc::strong_count(lock) > 1);
            }
            locks.entry(key.clone()).or_default().clone()
        };
        let _serialized = lock.lock().await;
        let (connection, challenge) = match self.policy.begin_sign_in(url.as_str()) {
            Begin::Answer {
                connection,
                challenge,
            } => (connection, challenge),
            Begin::SignedIn => return Ok(()),
            Begin::Refused => return Err(SIGN_IN_REFUSED),
            Begin::Declined => return Err(SIGN_IN_REQUIRED),
        };
        // Nothing was sent yet, so the relay has not seen the key.
        let event = sign_in_event(keys, url, &challenge).ok_or(SIGN_IN_REQUIRED)?;
        let (reply, answered) = oneshot::channel();
        if !self
            .policy
            .arm_sign_in(url.as_str(), connection, &event, challenge, reply)
        {
            return Err(SIGN_IN_REQUIRED);
        }
        // From here the answer is armed on the connection. The guard withdraws
        // it however this future ends: a failed write, no reply in time, or the
        // caller's own timeout dropping the future mid-wait (S8.1 A5).
        let mut waiting = Waiting {
            policy: &self.policy,
            url: url.as_str(),
            connection,
            id: event.id,
            settled: false,
        };
        if relay
            .send_msg(ClientMessage::Auth(Cow::Owned(event)))
            .await
            .is_err()
        {
            return Err(SIGN_IN_REQUIRED);
        }
        match tokio::time::timeout(self.timeout, answered).await {
            Ok(Ok(reply)) => {
                waiting.settled = true;
                match reply {
                    AuthReply::Accepted => Ok(()),
                    AuthReply::Refused => Err(SIGN_IN_REFUSED),
                    AuthReply::Withdrawn => Err(SIGN_IN_REQUIRED),
                }
            }
            Ok(Err(_)) | Err(_) => Err(SIGN_IN_REFUSED),
        }
    }
}

/// An armed sign-in the caller is waiting on. Dropping it before the relay's
/// reply settled it abandons the answer on its connection, so a cancelled
/// sign-in cannot stay "awaited" there and decline every later one.
struct Waiting<'a> {
    policy: &'a ConnectionPolicy,
    url: &'a str,
    connection: u64,
    id: nostr::event::EventId,
    settled: bool,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        if !self.settled {
            self.policy
                .abandon_sign_in(self.url, self.connection, self.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nostr::event::Kind;
    use nostr::nips::nip42;

    #[test]
    fn sign_in_event_is_kind_22242_for_exactly_this_relay_and_challenge() {
        let keys = Keys::generate();
        let relay = RelayUrl::parse("wss://relay.example").unwrap();
        let event = sign_in_event(&keys, &relay, "nonce").unwrap();
        assert_eq!(event.kind, Kind::Authentication);
        assert_eq!(event.pubkey, keys.public_key());
        assert!(event.content.is_empty());
        assert!(nip42::is_valid_auth_event(&event, &relay, "nonce"));
        assert!(!nip42::is_valid_auth_event(&event, &relay, "other"));
        let other = RelayUrl::parse("wss://other.example").unwrap();
        assert!(!nip42::is_valid_auth_event(&event, &other, "nonce"));
        event.verify().unwrap();
    }

    #[test]
    fn failure_texts_use_the_error_code_display() {
        use crate::{ErrorCode, SocialError};
        for (text, code, message) in [
            (
                SIGN_IN_REQUIRED,
                ErrorCode::RelayAuthRequired,
                "This relay requires sign-in.",
            ),
            (
                SIGN_IN_REFUSED,
                ErrorCode::RelayAuthRefused,
                "nosblox signed in to this relay; it did not accept the sign-in.",
            ),
        ] {
            assert_eq!(text, SocialError::new(code, message).to_string());
            assert!(is_sign_in_failure(text));
        }
        assert!(!is_sign_in_failure("RELAY_UNREACHABLE: x"));
    }

    #[test]
    fn the_operation_reports_sign_in_only_when_every_relay_failed_on_it() {
        use crate::ErrorCode;
        let all = [SIGN_IN_REQUIRED, SIGN_IN_REFUSED];
        assert_eq!(
            every_relay_needs_sign_in(all.into_iter()).unwrap().code,
            ErrorCode::RelayAuthRequired
        );
        let mixed = [SIGN_IN_REQUIRED, "The relay did not answer in time."];
        assert!(every_relay_needs_sign_in(mixed.into_iter()).is_none());
        assert!(every_relay_needs_sign_in(std::iter::empty()).is_none());
    }

    #[test]
    fn refuses_account_matches_restricted_and_blocked_prefixes() {
        for reason in [
            "restricted: your public key is not in the whitelist",
            "  blocked: you are banned",
            "relay closed subscription: restricted: not whitelisted",
            "error: blocked: no",
            ACCOUNT_REFUSED,
        ] {
            assert!(refuses_account(reason), "{reason}");
        }
        for reason in [
            "auth-required: sign in",
            "invalid: bad event",
            "The relay did not answer in time.",
            "this text mentions restricted: only later",
            "not restricted",
            SIGN_IN_REQUIRED,
        ] {
            assert!(!refuses_account(reason), "{reason}");
        }
        use crate::{ErrorCode, SocialError};
        assert_eq!(
            ACCOUNT_REFUSED,
            SocialError::new(
                ErrorCode::RelayRestricted,
                "This relay does not accept this account."
            )
            .to_string()
        );
    }

    /// Restricted vs sign-in vs unreachable vs mixed.
    #[test]
    fn every_relay_refused_tells_restricted_apart_from_sign_in_and_unreachable() {
        use crate::ErrorCode;
        let code = |errors: &[&str]| every_relay_refused(errors.iter().copied()).map(|e| e.code);
        let restricted = "restricted: your public key is not in the whitelist";
        let timeout = "The relay did not answer in time.";
        // Every relay refused the account.
        assert_eq!(
            code(&[restricted, "blocked: banned"]),
            Some(ErrorCode::RelayRestricted)
        );
        assert_eq!(code(&[ACCOUNT_REFUSED]), Some(ErrorCode::RelayRestricted));
        // Every relay asked for a sign-in: unchanged.
        assert_eq!(
            code(&[SIGN_IN_REQUIRED, SIGN_IN_REFUSED]),
            Some(ErrorCode::RelayAuthRequired)
        );
        // No relay answered: the caller's unreachable error.
        assert_eq!(code(&[timeout, "connection refused"]), None);
        assert_eq!(code(&[]), None);
        // Mixed: the refusal the player can act on wins.
        assert_eq!(
            code(&[restricted, timeout]),
            Some(ErrorCode::RelayRestricted)
        );
        assert_eq!(
            code(&[restricted, SIGN_IN_REQUIRED]),
            Some(ErrorCode::RelayRestricted)
        );
        assert_eq!(code(&[SIGN_IN_REQUIRED, timeout]), None);
        // Netstr 2026-11-30: a busy relay is neither down nor refusing the account.
        let busy = "rate-limited: slow down there chief";
        assert_eq!(code(&[busy]), Some(ErrorCode::RelayRateLimited));
        assert_eq!(
            code(&[crate::busy::RATE_LIMITED, timeout]),
            Some(ErrorCode::RelayRateLimited)
        );
        assert_eq!(code(&[busy, restricted]), Some(ErrorCode::RelayRestricted));
        assert_eq!(
            code(&[SIGN_IN_REQUIRED, SIGN_IN_REFUSED]),
            Some(ErrorCode::RelayAuthRequired)
        );
        assert_eq!(
            code(&[busy, SIGN_IN_REQUIRED]),
            Some(ErrorCode::RelayRateLimited)
        );
        let error = every_relay_refused([busy].into_iter()).unwrap();
        assert!(!error.message.contains("chief"), "{error}");
        assert_eq!(
            error.to_string(),
            "RELAY_RATE_LIMITED: Your relay is busy right now; nosblox will retry."
        );
        let error = every_relay_refused([restricted].into_iter()).unwrap();
        assert!(!error.message.contains("whitelist"), "{error}");
    }

    #[test]
    fn needs_sign_in_matches_the_machine_readable_prefix() {
        assert!(needs_sign_in("auth-required: you must auth"));
        assert!(needs_sign_in(
            "operation rejected: auth-required: you must auth"
        ));
        assert!(!needs_sign_in(
            "blocked: auth-required is not a prefix here"
        ));
        assert!(!needs_sign_in("restricted: no"));
    }
}
