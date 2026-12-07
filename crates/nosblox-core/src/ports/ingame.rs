//! In-game invites of a lobby host's window (ports-m4.md SD15; the shared contract
//! is BO2Rust `docs/designs/ingame-invites.md` section 2).
//!
//! Two files in `<session>/control/`, next to the `bo2rust-client-control/v1` stream
//! and independent of it:
//! - `invites.json` (`bo2rust-client-invites/v1`), written by nosblox only: up to 8
//!   offers, each an invite ID, a display name, a state and a closed error code. It is
//!   written as `invites.json.tmp` (created new, user-only) and renamed over the old
//!   file. Its `revision` rises with every write, also across app restarts: it is
//!   derived from the file on disk and from the clock, never from memory.
//! - `answer-<seq>.json` (`bo2rust-client-invite-answer/v1`), written by the window:
//!   join or dismiss, by invite ID. nosblox reads each one bounded and strictly, then
//!   deletes it, whether it was valid or not; a link is removed, never followed.
//!
//! Nothing here creates the control folder: the lobby host session creates it at
//! start and deletes it with the other secret files at its end (SD13). With no folder
//! the feature is off and nothing is written. No join code, key or relay data ever
//! reaches these files: a display name or an ID that holds a code this session knows
//! (its own, or a friend's code file in flight) is replaced or dropped, and the
//! session-end code scan covers both files.
//!
//! Diagnostics: `invite.offer` (count, ids, revision) at each write. Never a name.

use super::{
    control::{self, Connection, MAX_ENTRIES},
    secret::{self, CONTROL_DIR, JOIN_CODE_FILE},
};
use crate::{Error, Result, catalog::Package};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const INVITES_SCHEMA: &str = "bo2rust-client-invites/v1";
pub const ANSWER_SCHEMA: &str = "bo2rust-client-invite-answer/v1";
/// The desktop's request to `port-ingame` (stdin).
pub const REQUEST_SCHEMA: &str = "nosblox-port-ingame/v1";
pub const INVITES_FILE: &str = "invites.json";
const INVITES_TEMP: &str = "invites.json.tmp";
/// Most offers in `invites.json` (the contract's limit).
pub const MAX_OFFERS: usize = 8;
/// Largest `invites.json`, answer file and `port-ingame` request.
pub const MAX_FILE: usize = 4096;
/// The name shown for a friend whose name is not 1 to 32 printable ASCII characters.
pub const FALLBACK_NAME: &str = "A friend";
const MAX_NAME: usize = 32;
const MAX_ID: usize = 96;
/// Most answers acted on per call; the rest wait for the next call.
const MAX_ANSWERS: usize = 64;

/// The contract's closed set of failure codes (section 2.3).
pub const OFFER_ERRORS: [&str; 12] = [
    "EXPIRED",
    "REVOKED",
    "ENDED",
    "UPDATE_REQUIRED",
    "NO_DETAILS",
    "HOST_UNREACHABLE",
    "LOBBY_FULL",
    "JOIN_CODE_REJECTED",
    "BASELINE_MISMATCH",
    "LOCAL_NETWORK_BLOCKED",
    "BUSY",
    "FAILED",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OfferState {
    Offered,
    Joining,
    Failed,
}

/// One entry of `invites.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub id: String,
    pub from: String,
    pub state: OfferState,
    pub error: Option<String>,
}

/// `invites.json` as written and read back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InvitesDoc {
    pub schema: String,
    pub revision: u64,
    pub invites: Vec<Offer>,
}

/// The contract's ID alphabet: 1 to 96 characters of `[A-Za-z0-9._:-]`.
pub fn valid_id(id: &str) -> bool {
    (1..=MAX_ID).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}

/// True when `text` could hold a join code in any form the code scan knows: a run of
/// 20 or more Crockford characters (any case) once `-` is taken out. A friend chooses
/// their own name and knows their own lobby's code, so a name that looks like a code
/// is never shown, whichever code it is.
pub fn looks_like_code(text: &str) -> bool {
    let mut run = 0usize;
    for byte in text.bytes().filter(|byte| *byte != b'-') {
        let upper = byte.to_ascii_uppercase();
        if upper.is_ascii_digit() || (upper.is_ascii_uppercase() && !b"ILOU".contains(&upper)) {
            run += 1;
            if run >= secret::CODE_LEN {
                return true;
            }
        } else {
            run = 0;
        }
    }
    false
}

/// A display name the window may show: 1 to 32 printable ASCII characters (0x20 to
/// 0x7E), not only spaces, that does not look like a join code
/// ([`looks_like_code`]); anything else is [`FALLBACK_NAME`].
pub fn display_name(name: &str) -> String {
    let fits = (1..=MAX_NAME).contains(&name.len())
        && name.bytes().all(|b| (0x20..=0x7e).contains(&b))
        && !name.trim().is_empty()
        && !looks_like_code(name);
    if fits {
        name.to_owned()
    } else {
        FALLBACK_NAME.to_owned()
    }
}

/// One offer the desktop asks for: the entry plus the lobby address it is for (only
/// a joinable invite has one), so an offer for the lobby the window is in is left out.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfferRequest {
    pub id: String,
    pub from: String,
    pub state: OfferState,
    pub error: Option<String>,
    pub server: Option<String>,
}

/// `nosblox-port-ingame/v1`: `offers` null reads answers only; a list (possibly empty)
/// is mirrored into `invites.json`. `answersSince` (Unix ms, optional): an answer file
/// last written before it is stale (a press from before this app run) and is deleted
/// unread.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IngameRequest {
    pub schema: String,
    pub offers: Option<Vec<OfferRequest>>,
    #[serde(default, rename = "answersSince")]
    pub answers_since: Option<u64>,
}

impl IngameRequest {
    /// Strict: at most [`MAX_FILE`] bytes, the schema, no unknown member.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let refused = || {
            Error::new(
                "INGAME_REQUEST",
                "The in-game invite request is not a nosblox-port-ingame/v1 document",
            )
        };
        if bytes.len() > MAX_FILE {
            return Err(refused());
        }
        let request: Self = serde_json::from_slice(bytes).map_err(|_| refused())?;
        if request.schema != REQUEST_SCHEMA {
            return Err(refused());
        }
        Ok(request)
    }
}

/// The offers exactly as they will be written: valid unique IDs only, newest first as
/// given, at most [`MAX_OFFERS`]; names cleaned; an error only on a failed offer and
/// only from the closed set (an unknown one is `FAILED`). An offer for the lobby the
/// window is in (`current`) is left out. `codes` are the join codes this session
/// knows: an ID holding one is dropped and a name holding one is [`FALLBACK_NAME`].
pub fn normalize(
    requested: &[OfferRequest],
    current: Option<&Connection>,
    codes: &[String],
) -> Vec<Offer> {
    let holds = |text: &str| codes.iter().any(|code| secret::text_holds_code(text, code));
    let here = current.and_then(|current| current.server.as_deref());
    let mut offers: Vec<Offer> = Vec::new();
    for offer in requested {
        if !valid_id(&offer.id)
            || holds(&offer.id)
            || offers.iter().any(|kept| kept.id == offer.id)
            || (offer.server.is_some() && offer.server.as_deref() == here)
        {
            continue;
        }
        let from = if holds(&offer.from) {
            FALLBACK_NAME.to_owned()
        } else {
            display_name(&offer.from)
        };
        let error = (offer.state == OfferState::Failed).then(|| {
            let code = offer.error.as_deref().unwrap_or_default();
            OFFER_ERRORS
                .iter()
                .find(|known| **known == code)
                .copied()
                .unwrap_or("FAILED")
                .to_owned()
        });
        offers.push(Offer {
            id: offer.id.clone(),
            from,
            state: offer.state,
            error,
        });
        if offers.len() == MAX_OFFERS {
            break;
        }
    }
    offers
}

fn control_dir(session_dir: &Path) -> PathBuf {
    session_dir.join(CONTROL_DIR)
}

/// `invites.json` of a session, strictly; None when missing, too large or malformed.
pub fn read_invites(session_dir: &Path) -> Option<InvitesDoc> {
    let bytes = control::read_control(&control_dir(session_dir).join(INVITES_FILE))?;
    let doc: InvitesDoc = serde_json::from_slice(&bytes).ok()?;
    let valid = doc.schema == INVITES_SCHEMA
        && doc.invites.len() <= MAX_OFFERS
        && doc.invites.iter().all(|offer| {
            valid_id(&offer.id)
                && display_name(&offer.from) == offer.from
                && match offer.state {
                    OfferState::Failed => offer
                        .error
                        .as_deref()
                        .is_some_and(|code| OFFER_ERRORS.contains(&code)),
                    _ => offer.error.is_none(),
                }
        });
    valid.then_some(doc)
}

/// What [`write_invites`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Written {
    /// No control folder: the feature is off and nothing was written.
    NoControl,
    /// The file already holds these offers (its revision).
    Unchanged(u64),
    /// Written with this revision.
    Wrote(u64),
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// A rename that replaces the target, retrying while the window still reads it
/// (Windows sharing violations).
fn rename_retrying(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut attempt = 0;
    loop {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(error) if attempt < 20 && matches!(error.raw_os_error(), Some(5 | 32 | 33)) => {
                attempt += 1;
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(error) => return Err(error),
        }
    }
}

/// The control folder when it exists as a plain user-only folder; None when absent.
fn existing_control(session_dir: &Path) -> Result<Option<PathBuf>> {
    let control = control_dir(session_dir);
    match fs::symlink_metadata(&control) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
        Ok(_) => {}
    }
    secret::check_user_only_dir(&control)?;
    Ok(Some(control))
}

fn exchange_lock(control: &Path) -> Result<fs::File> {
    let path = control.join("invites.lock");
    match fs::symlink_metadata(&path) {
        Ok(_) => crate::util::reject_link(&path)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    let until = Instant::now() + Duration::from_millis(500);
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(fs::TryLockError::WouldBlock) if Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(fs::TryLockError::WouldBlock) => {
                return Err(Error::new(
                    "INGAME_BUSY",
                    "Another invite exchange is in progress",
                ));
            }
            Err(fs::TryLockError::Error(error)) => return Err(error.into()),
        }
    }
}

/// Mirrors `offers` (already [`normalize`]d) into `invites.json`. Never creates the
/// control folder. Skips the write when the file already holds the same offers.
pub fn write_invites(session_dir: &Path, offers: &[Offer]) -> Result<Written> {
    let Some(control) = existing_control(session_dir)? else {
        return Ok(Written::NoControl);
    };
    let _exchange = exchange_lock(&control)?;
    let offers = &offers[..offers.len().min(MAX_OFFERS)];
    let previous = read_invites(session_dir);
    if let Some(previous) = &previous
        && previous.invites == offers
    {
        return Ok(Written::Unchanged(previous.revision));
    }
    // Above the last one written, and above any this or an earlier app could have
    // written before (they too take the clock), so the window never ignores it.
    let revision = previous
        .map_or(0, |previous| previous.revision)
        .saturating_add(1)
        .max(now_ms());
    let mut doc = InvitesDoc {
        schema: INVITES_SCHEMA.to_owned(),
        revision,
        invites: offers.to_vec(),
    };
    let mut bytes = serde_json::to_vec(&doc)?;
    while bytes.len() > MAX_FILE {
        doc.invites.pop();
        bytes = serde_json::to_vec(&doc)?;
    }
    let temp = control.join(INVITES_TEMP);
    if !secret::remove_file_retrying(&temp) {
        return Err(Error::new(
            "INGAME_WRITE",
            format!("Could not replace {CONTROL_DIR}/{INVITES_TEMP}"),
        ));
    }
    secret::create_user_only(&temp, &bytes)?;
    if let Err(error) = rename_retrying(&temp, &control.join(INVITES_FILE)) {
        secret::remove_file_retrying(&temp);
        return Err(error.into());
    }
    Ok(Written::Wrote(revision))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnswerKind {
    Join,
    Dismiss,
}

/// One answer the window wrote, checked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Answer {
    pub seq: u32,
    pub invite: String,
    pub answer: AnswerKind,
}

/// The answers [`take_answers`] read, by seq, and how many files it refused.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Answers {
    pub answers: Vec<Answer>,
    pub rejected: usize,
    /// Answer files older than `answersSince`, deleted unread.
    pub stale: usize,
}

/// `answer-<seq>.json` with `seq` a canonical decimal `u32` from 1 (the window's first).
pub fn answer_seq(name: &str) -> Option<u32> {
    let digits = name.strip_prefix("answer-")?.strip_suffix(".json")?;
    let seq: u32 = digits.parse().ok()?;
    (seq >= 1 && seq.to_string() == digits).then_some(seq)
}

fn parse_answer(bytes: &[u8], seq: u32) -> Option<Answer> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Doc {
        schema: String,
        seq: u32,
        invite: String,
        answer: AnswerKind,
    }
    let doc: Doc = serde_json::from_slice(bytes).ok()?;
    (doc.schema == ANSWER_SCHEMA && doc.seq == seq && valid_id(&doc.invite)).then_some(Answer {
        seq,
        invite: doc.invite,
        answer: doc.answer,
    })
}

/// Reads and deletes the window's answers (at most 64 per call, lowest seq first).
/// A malformed file, a link or a file that is not a regular file is removed and
/// counted as rejected. An answer whose file could not be deleted is not returned,
/// so it is never acted on twice. A file last written before `since` is deleted unread
/// (stale). With no control folder there is nothing.
pub fn take_answers(session_dir: &Path, since: Option<SystemTime>) -> Answers {
    let mut taken = Answers::default();
    let Ok(Some(control)) = existing_control(session_dir) else {
        return taken;
    };
    let Ok(_exchange) = exchange_lock(&control) else {
        return taken;
    };
    let Ok(entries) = fs::read_dir(&control) else {
        return taken;
    };
    let mut found: Vec<(u32, PathBuf)> = entries
        .take(MAX_ENTRIES)
        .flatten()
        .filter_map(|entry| {
            let seq = answer_seq(&entry.file_name().to_string_lossy())?;
            Some((seq, entry.path()))
        })
        .collect();
    found.sort();
    for (seq, path) in found.into_iter().take(MAX_ANSWERS) {
        let meta = fs::symlink_metadata(&path).ok();
        let regular = meta.as_ref().is_some_and(fs::Metadata::is_file);
        let stale = regular
            && since.is_some_and(|since| {
                meta.as_ref()
                    .and_then(|meta| meta.modified().ok())
                    .is_none_or(|written| written < since)
            });
        if stale {
            if secret::remove_file_if_present(&path).unwrap_or(false) {
                taken.stale += 1;
            }
            continue;
        }
        let answer = if regular {
            control::read_control(&path).and_then(|bytes| parse_answer(&bytes, seq))
        } else {
            None
        };
        let removed = secret::remove_file_if_present(&path).unwrap_or(false);
        match answer {
            Some(answer) if removed => taken.answers.push(answer),
            None if removed => taken.rejected += 1,
            _ => {}
        }
    }
    taken
}

/// The join codes this session knows: its own lobby's and any friend's code file in
/// flight. Unreadable files are skipped.
fn session_codes(session_dir: &Path) -> Vec<String> {
    let mut codes = secret::control_codes(session_dir);
    if let Ok(own) = secret::read_join_code(&session_dir.join(JOIN_CODE_FILE)) {
        codes.push(own);
    }
    codes
}

/// `port-ingame --json`: what one call did. No name and no code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IngameReport {
    pub package: String,
    pub session_id: String,
    /// The control folder exists (the feature is on for this session).
    pub control: bool,
    /// `invites.json` was written by this call.
    pub written: bool,
    /// The revision `invites.json` holds after this call (None: not written yet).
    pub revision: Option<u64>,
    /// The IDs `invites.json` holds after this call, in order.
    pub offered: Vec<String>,
    pub answers: Vec<Answer>,
    pub rejected: usize,
    /// Answer files from before `answersSince`, deleted unread.
    pub stale: usize,
    /// Where the window is (`current.json`).
    pub connection: Option<Connection>,
}

/// `port-ingame`: for the running lobby host whose window can switch, mirrors the
/// requested offers (when given) and takes the window's answers. Play and joiner
/// sessions are refused (`SWITCH_UNSUPPORTED`), as `port-switch` refuses them.
pub fn ingame(
    package: &Package,
    data_dir: &Path,
    offers: Option<&[OfferRequest]>,
) -> Result<IngameReport> {
    ingame_since(package, data_dir, offers, None)
}

/// [`ingame`] with `answersSince` (Unix ms): older answer files are deleted unread.
pub fn ingame_since(
    package: &Package,
    data_dir: &Path,
    offers: Option<&[OfferRequest]>,
    answers_since: Option<u64>,
) -> Result<IngameReport> {
    let target = control::find_target(package, data_dir)?;
    let session_dir = target.plan.session_dir.clone();
    let connection = super::session::observed_connection(&session_dir, &target.id, target.host_pid);
    let control = existing_control(&session_dir)?.is_some();
    let mut written = false;
    let mut revision = None;
    let mut offered = None;
    if let Some(requested) = offers {
        let normalized = normalize(requested, connection.as_ref(), &session_codes(&session_dir));
        match write_invites(&session_dir, &normalized)? {
            Written::NoControl => {}
            Written::Unchanged(at) => revision = Some(at),
            Written::Wrote(at) => {
                written = true;
                revision = Some(at);
                let ids: Vec<&str> = normalized.iter().map(|offer| offer.id.as_str()).collect();
                nosblox_diag::info(
                    "invite.offer",
                    Some(&target.id),
                    serde_json::json!({"session": target.id, "count": ids.len(),
                        "ids": ids, "revision": at}),
                );
            }
        }
        if control {
            offered = Some(normalized.into_iter().map(|offer| offer.id).collect());
        }
    }
    let offered = offered.unwrap_or_else(|| {
        read_invites(&session_dir)
            .map(|doc| doc.invites.into_iter().map(|offer| offer.id).collect())
            .unwrap_or_default()
    });
    if revision.is_none() {
        revision = read_invites(&session_dir).map(|doc| doc.revision);
    }
    let since = answers_since.map(|ms| UNIX_EPOCH + Duration::from_millis(ms));
    let taken = take_answers(&session_dir, since);
    Ok(IngameReport {
        package: package.id.clone(),
        session_id: target.id,
        control,
        written,
        revision,
        offered,
        answers: taken.answers,
        rejected: taken.rejected,
        stale: taken.stale,
        connection,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(id: &str, from: &str, state: OfferState, server: Option<&str>) -> OfferRequest {
        OfferRequest {
            id: id.into(),
            from: from.into(),
            state,
            error: None,
            server: server.map(str::to_owned),
        }
    }

    #[test]
    fn names_ids_and_errors_follow_the_contract() {
        assert_eq!(display_name("Mac 24GB"), "Mac 24GB");
        let longest = format!("{}Lo", "Lo ".repeat(10));
        assert_eq!(display_name(&longest), longest);
        // A name that could be a join code, in any form the code scan knows.
        for code in [
            "7K3M9PQRSTVWXYZ0ABCD",
            "7k3m9pqrstvwxyz0abcd",
            "7K3M9-PQRST-VWXYZ-0ABCD",
            "hi 7k3m9-pqrst-vwxyz-0abcd",
        ] {
            assert_eq!(display_name(code), FALLBACK_NAME, "{code}");
        }
        // Short Crockford runs and names with I, L, O or U are fine.
        assert_eq!(display_name("Mac 24GB"), "Mac 24GB");
        assert_eq!(display_name("ABCDEFGHJKMNPQRSTVW"), "ABCDEFGHJKMNPQRSTVW");
        assert_eq!(display_name("Player One Bold"), "Player One Bold");
        for bad in [
            "",
            "   ",
            "Zoë",
            "tab\there",
            "new\nline",
            "del\u{7f}",
            &format!("{longest}!"),
        ] {
            assert_eq!(display_name(bad), FALLBACK_NAME, "{bad:?}");
        }
        assert!(valid_id("8bbff5a5c0de4e0f9a1b2c3d4e5f6071"));
        assert!(valid_id("a.b_c:d-E9"));
        assert!(valid_id(&"a".repeat(96)));
        for bad in ["", "a b", "a/b", "é", &"a".repeat(97)] {
            assert!(!valid_id(bad), "{bad:?}");
        }
        let mut failed = request("one", "Ann", OfferState::Failed, None);
        failed.error = Some("NOT_A_CODE".into());
        let mut offered = request("two", "Bob", OfferState::Offered, None);
        offered.error = Some("BUSY".into());
        let mut busy = request("three", "Cy", OfferState::Failed, None);
        busy.error = Some("BUSY".into());
        let out = normalize(&[failed, offered, busy], None, &[]);
        assert_eq!(out[0].error.as_deref(), Some("FAILED"));
        assert_eq!(out[1].error, None);
        assert_eq!(out[2].error.as_deref(), Some("BUSY"));
    }

    #[test]
    fn normalize_drops_bad_duplicate_extra_and_current_offers() {
        let code = "7K3M9PQRSTVWXYZ0ABCD".to_owned();
        let mut requested = vec![
            request("bad id", "Ann", OfferState::Offered, None),
            request(
                "in-lobby",
                "Ann",
                OfferState::Offered,
                Some("10.0.0.5:4567"),
            ),
            request("a", "Ann", OfferState::Offered, Some("10.0.0.6:4567")),
            request("a", "Dup", OfferState::Offered, None),
            request(
                "x7K3M9PQRSTVWXYZ0ABCD",
                "Code id",
                OfferState::Offered,
                None,
            ),
            request("b", "7k3m9-pqrst-vwxyz-0abcd", OfferState::Joining, None),
        ];
        for index in 0..10 {
            requested.push(request(
                &format!("n{index}"),
                "N",
                OfferState::Offered,
                None,
            ));
        }
        let current = Connection {
            state: control::ConnectionState::Remote,
            server: Some("10.0.0.5:4567".into()),
            player: Some(2),
            last_seq: 1,
        };
        let out = normalize(&requested, Some(&current), std::slice::from_ref(&code));
        let ids: Vec<&str> = out.iter().map(|offer| offer.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "n0", "n1", "n2", "n3", "n4", "n5"]);
        assert_eq!(out[0].from, "Ann");
        // A name holding the code, in any form, is replaced.
        assert_eq!(out[1].from, FALLBACK_NAME);
        assert_eq!(out[1].state, OfferState::Joining);
    }

    #[test]
    fn requests_and_answers_are_strict() {
        let ok = br#"{"schema":"nosblox-port-ingame/v1","offers":[{"id":"a","from":"Ann","state":"offered","error":null,"server":null}]}"#;
        assert_eq!(IngameRequest::parse(ok).unwrap().offers.unwrap().len(), 1);
        assert_eq!(
            IngameRequest::parse(br#"{"schema":"nosblox-port-ingame/v1","offers":null}"#)
                .unwrap()
                .offers,
            None
        );
        for bad in [
            br#"{"schema":"other/v1","offers":null}"#.to_vec(),
            br#"{"schema":"nosblox-port-ingame/v1","offers":null,"x":1}"#.to_vec(),
            br#"{"schema":"nosblox-port-ingame/v1","offers":[{"id":"a","from":"A","state":"gone","error":null,"server":null}]}"#.to_vec(),
            format!(r#"{{"schema":"nosblox-port-ingame/v1","offers":null,"pad":"{}"}}"#, "x".repeat(4096)).into_bytes(),
        ] {
            assert_eq!(IngameRequest::parse(&bad).unwrap_err().code, "INGAME_REQUEST");
        }
        let answer = br#"{"schema":"bo2rust-client-invite-answer/v1","seq":3,"invite":"abc","answer":"join"}"#;
        assert_eq!(
            parse_answer(answer, 3),
            Some(Answer {
                seq: 3,
                invite: "abc".into(),
                answer: AnswerKind::Join
            })
        );
        assert_eq!(
            parse_answer(answer, 4),
            None,
            "seq must match the file name"
        );
        for bad in [
            &br#"{"schema":"bo2rust-client-invite-answer/v1","seq":3,"invite":"abc","answer":"maybe"}"#[..],
            br#"{"schema":"bo2rust-client-invite-answer/v1","seq":3,"invite":"a b","answer":"join"}"#,
            br#"{"schema":"bo2rust-client-invite-answer/v2","seq":3,"invite":"abc","answer":"join"}"#,
            br#"{"schema":"bo2rust-client-invite-answer/v1","seq":3,"invite":"abc","answer":"join","x":0}"#,
            b"not json",
        ] {
            assert_eq!(parse_answer(bad, 3), None);
        }
        assert_eq!(answer_seq("answer-7.json"), Some(7));
        for name in [
            "answer-07.json",
            "answer-0.json",
            "answer-7.json.tmp",
            "answer-.json",
            "answer-x.json",
            "answer-4294967296.json",
            "cmd-7.json",
        ] {
            assert_eq!(answer_seq(name), None, "{name}");
        }
    }
}
