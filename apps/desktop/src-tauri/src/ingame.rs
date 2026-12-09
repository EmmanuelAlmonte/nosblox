//! In-game invites, the launcher's half (ports-m4.md SD15; the shared contract is
//! BO2Rust `docs/designs/ingame-invites.md` sections 2 and 4).
//!
//! While a BO2Rust lobby host whose window can switch runs, [`bridge`] runs in this
//! backend, whatever page is open or whether the window is open at all:
//! - it checks the inbox at least every 5 s, and at once when the live inbox wakes;
//! - it mirrors the BO2Rust invites the game may offer into the session's
//!   `control/invites.json` within a second of a change. Pending invites, accepted
//!   invites waiting for details and joinable invites can be offered. The core uses
//!   the session host's view to exclude the lobby the window is already in.
//! - while anything is offered it reads the window's answers every second.
//!
//! A `join` answer is the player's confirmation (SD15): Accept if still pending, wait
//! at most 60 s for the join details, then the same Join as the app's button
//! ([`ports::join_action`], `confirmed = true`) under [`Busy`]. The offer shows
//! `joining` meanwhile and goes once the window is admitted, or shows `failed` with a
//! closed code. A `dismiss` answer hides that invite in the game for this session only
//! (memory); the invite stays in Play together and nothing is sent.
//!
//! Records: `invite.answer` (diagnostics) and `ingame-answer` (`port-actions.log`) per
//! answer, with the invite ID and the outcome. Never a display name and never a code:
//! names stay in memory and in the user-only offers file, and a name or ID that holds
//! a stored join code is never offered.
//!
//! What follows `failed` (the contract leaves it open; the implementation's choice of
//! 2026-12-01, pending the coordinator's review, ports-m4.md "SD15 implementation notes"): the code shows for [`Timing::failed_for`]; then a lasting refusal
//! (`UPDATE_REQUIRED`, `BASELINE_MISMATCH`, `JOIN_CODE_REJECTED`, `EXPIRED`,
//! `REVOKED`, `ENDED`) hides the invite in the game for the session, and any other
//! code offers it again.

use crate::{
    ports::{self, Busy, PortRuntime, Ports},
    signal::{IngameNow, IngameStage},
    social::SocialHub,
};
use nosblox_social::Contact;
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Deref,
    sync::{Arc, Mutex, OnceLock, PoisonError},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{ipc::InvokeBody, Manager};

/// The bridge's periods (the contract's bounds; tests shorten them).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timing {
    /// Mirror and answer period: "within 1 s".
    pub tick: Duration,
    /// Inbox check period when the live inbox stays quiet: "at least every 5 s".
    pub inbox_every: Duration,
    /// How long a Join waits for the host's join details.
    pub details_wait: Duration,
    /// How long a failure stays on the offer before what follows `failed`.
    pub failed_for: Duration,
    /// Failed exchanges in a row after which the bridge leaves it to the next look.
    pub max_failures: u32,
}
impl Default for Timing {
    fn default() -> Self {
        Self {
            tick: Duration::from_secs(1),
            inbox_every: Duration::from_secs(5),
            details_wait: Duration::from_secs(60),
            failed_for: Duration::from_secs(12),
            max_failures: MAX_FAILURES,
        }
    }
}

/// Failed exchanges in a row after which the bridge releases its claim.
const MAX_FAILURES: u32 = 60;
/// Shortest pass of the loop, so a live inbox that keeps waking never spins it.
const MIN_PASS: Duration = Duration::from_millis(200);

/// Codes after which an invite is not offered again this session.
const LASTING: [&str; 6] = [
    "UPDATE_REQUIRED",
    "BASELINE_MISMATCH",
    "JOIN_CODE_REJECTED",
    "EXPIRED",
    "REVOKED",
    "ENDED",
];

/// The name the game shows for a friend: their profile's display name, else its name,
/// else the petname (the order of `contactName` in `socialMapping.ts`), cleaned to 1 to
/// 32 printable ASCII characters that do not look like a join code or a key and hold
/// none of `codes`; anything else is "A friend". No npub or short key ever reaches the
/// window (contract section 2). The CLI checks it again.
pub(crate) fn friend_name(contact: Option<&Contact>, codes: &[String]) -> String {
    let chosen = contact.and_then(|contact| {
        let profile = contact.profile.as_ref();
        [
            profile.and_then(|p| p.display_name.clone()),
            profile.and_then(|p| p.name.clone()),
            contact.petname.clone(),
        ]
        .into_iter()
        .flatten()
        .find(|name| !name.trim().is_empty())
    });
    let fits = |name: &str| {
        (1..=32).contains(&name.len())
            && name.bytes().all(|b| (0x20..=0x7e).contains(&b))
            && !looks_like_code(name)
            && !looks_like_key(name)
            && !codes.iter().any(|code| ports::holds_code(name, code))
    };
    match chosen {
        Some(name) if fits(&name) => name,
        _ => FALLBACK_NAME.to_owned(),
    }
}

/// A Nostr key in its bech32 or hex form, or its shortened form (`npub1abcd...wxyz`).
fn looks_like_key(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    ["npub1", "nsec1", "nprofile1"]
        .iter()
        .any(|prefix| lower.contains(prefix))
        || text
            .split(|c: char| !c.is_ascii_hexdigit())
            .any(|run| run.len() >= 16)
}

pub(crate) const FALLBACK_NAME: &str = "A friend";

/// A run of 20 or more Crockford characters (any case) once `-` is taken out: the
/// shape of a join code in every form the code scan knows (`ingame::looks_like_code`
/// in nosblox-core applies the same rule).
pub(crate) fn looks_like_code(text: &str) -> bool {
    let mut run = 0usize;
    for byte in text.bytes().filter(|byte| *byte != b'-') {
        let upper = byte.to_ascii_uppercase();
        if upper.is_ascii_digit() || (upper.is_ascii_uppercase() && !b"ILOU".contains(&upper)) {
            run += 1;
            if run >= 20 {
                return true;
            }
        } else {
            run = 0;
        }
    }
    false
}

/// The closed failure code (`ingame-invites.md` 2.3) of a failed in-game Join, from
/// the error of Accept or of the app's Join path.
pub(crate) fn failure_code(error: &str) -> &'static str {
    match ports::error_code(error) {
        // The port check before the CLI and the CLI's own SD7 check.
        "INSTALL_REQUIRED" | "REV_MISMATCH" | "PREPARED_MISMATCH" | "DIFFERENT_BUILD"
        | "PREPARED_CHANGED" | "VERSION_MISMATCH" => "UPDATE_REQUIRED",
        "HOST_UNREACHABLE" => "HOST_UNREACHABLE",
        "LOBBY_FULL" => "LOBBY_FULL",
        "JOIN_CODE_REJECTED" => "JOIN_CODE_REJECTED",
        "BASELINE_MISMATCH" => "BASELINE_MISMATCH",
        "LOCAL_NETWORK_BLOCKED" => "LOCAL_NETWORK_BLOCKED",
        "PORT_BUSY" => "BUSY",
        "GAME_ENDED" => "ENDED",
        // `port_join_target`'s refusals; their wording is pinned by a test.
        "SIGNAL_FLOW" => {
            let text = error.to_ascii_lowercase();
            if text.contains("expired") {
                "EXPIRED"
            } else if text.contains("cancelled") {
                "REVOKED"
            } else if text.contains("ended") {
                "ENDED"
            } else {
                "FAILED"
            }
        }
        _ => "FAILED",
    }
}

/// What the bridge shows for one invite besides plain `offered`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    Joining {
        from: String,
    },
    Failed {
        code: &'static str,
        at: Instant,
        from: String,
    },
}

/// The bridge's memory for this session: shared with the Join tasks.
#[derive(Debug, Default)]
pub(crate) struct Book {
    /// Dismissed in the game.
    pub dismissed: BTreeSet<String>,
    /// Failed for a lasting reason.
    pub hidden: BTreeSet<String>,
    pub marks: BTreeMap<String, Mark>,
    /// The session these belong to; a Join task of another session leaves them alone.
    pub session: Option<String>,
}

pub(crate) type Shared = Arc<Mutex<Book>>;

fn locked<T>(shared: &Shared, task: impl FnOnce(&mut Book) -> T) -> T {
    task(&mut shared.lock().unwrap_or_else(PoisonError::into_inner))
}

/// One offer as the bridge asks the CLI to write it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OfferOut {
    pub id: String,
    pub from: String,
    pub state: &'static str,
    pub error: Option<&'static str>,
    pub server: Option<String>,
}

/// The offers for `look`, newest first, at most 8: candidates not dismissed or
/// hidden, with their mark, then marked invites that are no longer candidates (a Join
/// whose invite was revoked meanwhile still shows how it ended). A failure older than
/// `failed_for` is cleared here: lasting codes hide the invite.
pub(crate) fn select(
    book: &mut Book,
    look: &crate::signal::IngameLook,
    now: Instant,
    failed_for: Duration,
) -> Vec<OfferOut> {
    let expired: Vec<(String, &'static str)> = book
        .marks
        .iter()
        .filter_map(|(id, mark)| match mark {
            Mark::Failed { code, at, .. } if now.duration_since(*at) >= failed_for => {
                Some((id.clone(), *code))
            }
            _ => None,
        })
        .collect();
    for (id, code) in expired {
        book.marks.remove(&id);
        if LASTING.contains(&code) {
            book.hidden.insert(id);
        }
    }
    let holds = |text: &str| look.codes.iter().any(|code| ports::holds_code(text, code));
    let mut offers = Vec::new();
    for (candidate, name) in look.candidates.iter().zip(&look.names) {
        let id = &candidate.invite_id;
        if book.dismissed.contains(id) || book.hidden.contains(id) || holds(id) {
            continue;
        }
        let (state, error) = match book.marks.get(id) {
            Some(Mark::Joining { .. }) => ("joining", None),
            Some(Mark::Failed { code, .. }) => ("failed", Some(*code)),
            None => ("offered", None),
        };
        offers.push(OfferOut {
            id: id.clone(),
            from: name.clone(),
            state,
            error,
            server: candidate.server.clone(),
        });
    }
    for (id, mark) in &book.marks {
        if offers.iter().any(|offer| &offer.id == id) || book.dismissed.contains(id) || holds(id) {
            continue;
        }
        let (state, error, from) = match mark {
            Mark::Joining { from } => ("joining", None, from),
            Mark::Failed { code, from, .. } => ("failed", Some(*code), from),
        };
        offers.push(OfferOut {
            id: id.clone(),
            from: from.clone(),
            state,
            error,
            server: None,
        });
    }
    offers.truncate(8);
    offers
}

/// `nosblox-port-ingame/v1`: `offers` null reads answers only; answer files older than
/// `since` (Unix ms) are deleted unread.
pub(crate) fn request(offers: Option<&[OfferOut]>, since: u64) -> Vec<u8> {
    let offers = offers.map(|offers| {
        offers
            .iter()
            .map(|offer| {
                nosblox_diag::fields!({"id": offer.id, "from": offer.from, "state": offer.state,
                    "error": offer.error, "server": offer.server})
            })
            .collect::<Vec<_>>()
    });
    nosblox_diag::fields!({"schema": "nosblox-port-ingame/v1", "offers": offers,
        "answersSince": since})
    .to_string()
    .into_bytes()
}

/// One answer from the CLI's report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AnswerIn {
    pub invite: String,
    pub join: bool,
}

/// What one invite exchange reported.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Report {
    pub control: bool,
    /// The session the CLI found: a new one (Stop, then Play within a tick) has a new
    /// control folder.
    pub session: Option<String>,
    /// Where the window is (`state server` of `current.json`): the CLI leaves out the
    /// offer for the lobby the window is in, so a move means writing the offers again.
    pub connection: Option<String>,
    pub answers: Vec<AnswerIn>,
}

pub(crate) fn report(text: &str) -> Result<Report, String> {
    let bad = || "CLI_JSON: the in-game invite report is not one the backend knows".to_string();
    let InvokeBody::Json(value) = ports::parse(text.to_owned()).map_err(|_| bad())? else {
        return Err(bad());
    };
    let control = value["control"].as_bool().ok_or_else(bad)?;
    let answers = value["answers"]
        .as_array()
        .ok_or_else(bad)?
        .iter()
        .filter_map(|answer| {
            let invite = answer["invite"].as_str()?.to_owned();
            let join = match answer["answer"].as_str()? {
                "join" => true,
                "dismiss" => false,
                _ => return None,
            };
            Some(AnswerIn { invite, join })
        })
        .collect();
    let session = value["sessionId"].as_str().map(str::to_owned);
    let connection = value["connection"].as_object().map(|connection| {
        format!(
            "{} {}",
            connection
                .get("state")
                .and_then(|v| v.as_str())
                .unwrap_or(""),
            connection
                .get("server")
                .and_then(|v| v.as_str())
                .unwrap_or("")
        )
    });
    Ok(Report {
        control,
        session,
        connection,
        answers,
    })
}

/// A call the bridge makes after an in-game Accept.
pub(crate) type AcceptedHook = Arc<dyn Fn(&Arc<SocialHub>) + Send + Sync>;
/// The guard the bridge holds around a Join.
pub(crate) type BusyHook = Arc<dyn Fn() -> Result<Option<Busy>, String> + Send + Sync>;

/// What a bridge may call besides the hub (tests replace these).
#[derive(Clone)]
pub(crate) struct Hooks {
    /// After an in-game Accept: the app starts its details watch, as the Accept button.
    pub accepted: AcceptedHook,
    /// The app's one-action-at-a-time guard; `Ok(None)` holds nothing (tests).
    pub busy: BusyHook,
}
impl Hooks {
    fn app() -> Self {
        Self {
            accepted: Arc::new(crate::signal::spawn_details_watch),
            busy: Arc::new(|| Busy::take().map(Some)),
        }
    }
}

/// `invite.answer`: the invite, the answer and what came of it. Never a name.
fn answered(ports: &Ports, invite: &str, join: bool, outcome: Result<&str, &str>) {
    let answer = if join { "join" } else { "dismiss" };
    let (level, text) = match outcome {
        Ok(text) => (nosblox_diag::Level::Info, text),
        Err(code) => (nosblox_diag::Level::Warn, code),
    };
    nosblox_diag::record(
        level,
        "invite.answer",
        Some(invite),
        ports.op(),
        nosblox_diag::fields!({"invite": invite, "answer": answer, "outcome": text}),
    );
    let logged = match outcome {
        Ok(_) => Ok(String::new()),
        Err(code) => Err(format!("{code}: in-game {answer}")),
    };
    ports.record("ingame-answer", Some(invite), &logged);
}

/// One in-game Join pressed in the window of `session`, from the answer to the window's
/// admission. Returns the closed failure code on failure.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn join_offer<R>(
    hub: &Arc<SocialHub>,
    runtime: R,
    ports: Ports,
    invite_id: &str,
    session: &str,
    timing: Timing,
    hooks: &Hooks,
) -> Result<(), &'static str>
where
    R: Deref<Target = PortRuntime>,
{
    let entered = Instant::now();
    let gone = |now: IngameNow, fallback: &'static str| match now {
        IngameNow::Gone(code) => code,
        IngameNow::Stage(_) => fallback,
    };
    let stage = hub.ingame_stage(invite_id).await;
    if stage == IngameNow::Stage(IngameStage::Joined) {
        // The app's Join got there first.
        return Ok(());
    }
    if stage == IngameNow::Stage(IngameStage::Pending) {
        let started = Instant::now();
        let accepted = hub.invite_respond(invite_id.to_owned(), true).await;
        ports.record_timed(
            "accept",
            Some(invite_id),
            &accepted
                .as_ref()
                .map(|_| String::new())
                .map_err(Clone::clone),
            Some(started.elapsed()),
        );
        if let Err(error) = accepted {
            return Err(gone(
                hub.ingame_stage(invite_id).await,
                failure_code(&error),
            ));
        }
        (hooks.accepted)(hub);
        hub.invites_changed();
    }
    let deadline = Instant::now() + timing.details_wait;
    let mut pause = Duration::ZERO;
    loop {
        if runtime.seen_ended() {
            return Err("ENDED");
        }
        match hub.ingame_stage(invite_id).await {
            IngameNow::Stage(IngameStage::Joinable) => break,
            IngameNow::Stage(IngameStage::Joined) => return Ok(()),
            IngameNow::Stage(IngameStage::Accepted) => {}
            IngameNow::Stage(IngameStage::Pending) => return Err("FAILED"),
            IngameNow::Gone(code) => return Err(code),
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("NO_DETAILS");
        }
        let look = hub.look_for_details().await;
        if look.changed {
            hub.invites_changed();
        }
        if look.arrived.is_empty() {
            let started = Instant::now();
            hub.details_pause(left.min(timing.tick * 2)).await;
            pause += started.elapsed();
        }
    }
    let details_ready = Instant::now();
    // The app's own Join of this invite holds the guard: wait for it, and its
    // success is this Join's success (the same invite, the same window).
    let _busy = loop {
        match (hooks.busy)() {
            Ok(busy) => break busy,
            Err(_)
                if ports::joining(invite_id)
                    && !deadline.saturating_duration_since(Instant::now()).is_zero() =>
            {
                hub.details_pause(timing.tick).await;
            }
            Err(_) => {
                return match hub.ingame_stage(invite_id).await {
                    IngameNow::Stage(IngameStage::Joined) => Ok(()),
                    _ => Err("BUSY"),
                };
            }
        }
    };
    let busy_acquired = Instant::now();
    match hub.ingame_stage(invite_id).await {
        IngameNow::Stage(IngameStage::Joined) => return Ok(()),
        IngameNow::Gone(code) => return Err(code),
        IngameNow::Stage(_) => {}
    }
    if runtime.seen_ended() {
        return Err("ENDED");
    }
    nosblox_diag::record(
        nosblox_diag::Level::Debug,
        "invite.join_offer.timing",
        Some(invite_id),
        ports.op(),
        nosblox_diag::fields!({
            "details_ready_ms": details_ready.duration_since(entered).as_millis() as u64,
            "pause_ms": pause.as_millis() as u64,
            "busy_wait_ms": busy_acquired.duration_since(details_ready).as_millis() as u64,
            "post_stage_ms": busy_acquired.elapsed().as_millis() as u64,
            "to_action_ms": entered.elapsed().as_millis() as u64,
        }),
    );
    // The Join moves this session's window (SD13); it never opens a lobby, and a
    // session that ended or was replaced meanwhile refuses (`GAME_ENDED`).
    let joined = ports::join_action(
        hub,
        &runtime,
        ports,
        invite_id.to_owned(),
        true,
        ports::JoinFrom::Game(session.to_owned()),
    )
    .await;
    hub.invites_changed();
    match joined {
        Ok(_) => Ok(()),
        Err(error) if ports::error_code(&error) == "SIGNAL_FLOW" => Err(gone(
            hub.ingame_stage(invite_id).await,
            failure_code(&error),
        )),
        Err(error) => Err(failure_code(&error)),
    }
}

/// The in-game invite bridge of one session (see the module notes). It ends when the
/// session ends, when the session's window cannot switch (`SWITCH_UNSUPPORTED`), when
/// the session has no control folder (a game started before SD15), or after
/// [`Timing::max_failures`] failed exchanges in a row (it then replaces the offers
/// with an empty list, best effort); then it frees its claim. The next look that sees
/// a running lobby host starts it again ([`ports::claim_ingame`]).
pub(crate) async fn bridge<R>(
    hub: &Arc<SocialHub>,
    runtime: R,
    ports: impl Fn() -> Result<Ports, String>,
    timing: Timing,
    hooks: Hooks,
) where
    R: Deref<Target = PortRuntime> + Clone + Send + Sync + 'static,
{
    let shared: Shared = Arc::default();
    let mut written: Option<Vec<OfferOut>> = None;
    let mut inbox_at: Option<Instant> = None;
    let mut woke = false;
    let mut failures = 0u32;
    let mut inbox_failing = false;
    let mut seen: Option<Vec<(String, IngameStage)>> = None;
    let mut session: Option<String> = None;
    let mut connection: Option<Option<String>> = None;
    let since = *APP_RUN.get_or_init(unix_ms);
    let mut left_offers = false;
    loop {
        let pass = Instant::now();
        if runtime.seen_ended() {
            break;
        }
        let check = woke || inbox_at.is_none_or(|at| at.elapsed() >= timing.inbox_every);
        if check {
            inbox_at = Some(Instant::now());
        }
        let look = hub.ingame_look(check).await.unwrap_or_default();
        // One record per run of failed inbox checks, not one every few seconds.
        match &look.error {
            Some(error) if !inbox_failing => {
                nosblox_diag::warn(
                    "invite.check",
                    None,
                    nosblox_diag::fields!({"by": "ingame", "error": crate::diag::redact(error)}),
                );
                inbox_failing = true;
            }
            Some(_) => {}
            None if check => inbox_failing = false,
            None => {}
        }
        // A new invite (or one that moved on) found by this check: the pages re-read.
        let now_seen: Vec<(String, IngameStage)> = look
            .candidates
            .iter()
            .map(|c| (c.invite_id.clone(), c.stage))
            .collect();
        if seen.as_ref().is_some_and(|before| *before != now_seen) {
            hub.invites_changed();
        }
        seen = Some(now_seen);
        let offers = locked(&shared, |book| {
            select(book, &look, Instant::now(), timing.failed_for)
        });
        let changed = written.as_ref() != Some(&offers);
        let joining = locked(&shared, |book| {
            book.marks
                .values()
                .any(|mark| matches!(mark, Mark::Joining { .. }))
        });
        let mut again = false;
        if changed || !offers.is_empty() || joining {
            let located = ports();
            let result = match &located {
                Ok(ports) => {
                    let ports = ports.clone();
                    let body = request(changed.then_some(offers.as_slice()), since);
                    tauri::async_runtime::spawn_blocking(move || ports.ingame(&body))
                        .await
                        .unwrap_or_else(|e| Err(format!("CLI_TASK: {e}")))
                }
                Err(error) => Err(error.clone()),
            };
            match result.and_then(|text| report(&text)) {
                Ok(report) if !report.control => break,
                Ok(report) => {
                    failures = 0;
                    if changed {
                        written = Some(offers.clone());
                    }
                    if report.session != session {
                        if session.is_some() {
                            // A new session this bridge outlived: its own control folder,
                            // and nothing of the old window carries over.
                            if !changed {
                                written = None;
                            }
                            again = true;
                        }
                        locked(&shared, |book| {
                            book.dismissed.clear();
                            book.hidden.clear();
                            book.marks.clear();
                            book.session = report.session.clone();
                        });
                        session = report.session.clone();
                    }
                    // The window moved (into a friend's lobby, or back home): the offer
                    // left out for the lobby it was in may come back.
                    if connection
                        .as_ref()
                        .is_some_and(|before| *before != report.connection)
                    {
                        if !changed {
                            written = None;
                        }
                        again = true;
                    }
                    connection = Some(report.connection.clone());
                    left_offers = written.as_ref().is_some_and(|w| !w.is_empty());
                    if let (Ok(ports), Some(session)) = (&located, &session) {
                        again |= answer(
                            hub,
                            &runtime,
                            ports,
                            &shared,
                            &offers,
                            report.answers,
                            session,
                            timing,
                            &hooks,
                        );
                    }
                }
                Err(error)
                    if ["SESSION_NOT_RUNNING", "SWITCH_UNSUPPORTED"]
                        .contains(&ports::error_code(&error)) =>
                {
                    break
                }
                Err(_) => {
                    failures += 1;
                    if failures >= timing.max_failures {
                        // Not a session end: leave the window no offer that never
                        // changes again (best effort; replaced, never deleted).
                        if left_offers {
                            if let Ok(ports) = ports() {
                                let body = request(Some(&[]), since);
                                let _ = tauri::async_runtime::spawn_blocking(move || {
                                    ports.ingame(&body)
                                })
                                .await;
                            }
                        }
                        break;
                    }
                }
            }
        }
        if again {
            continue;
        }
        woke = hub.inbox_pause(timing.tick).await;
        let spent = pass.elapsed();
        if spent < MIN_PASS {
            let rest = MIN_PASS - spent;
            let _ = tauri::async_runtime::spawn_blocking(move || std::thread::sleep(rest)).await;
        }
    }
    runtime.ingame_ended();
}

/// Acts on the window's answers; true when an offer changed and must be written now.
#[allow(clippy::too_many_arguments)]
fn answer<R>(
    hub: &Arc<SocialHub>,
    runtime: &R,
    ports: &Ports,
    shared: &Shared,
    offers: &[OfferOut],
    answers: Vec<AnswerIn>,
    session: &str,
    timing: Timing,
    hooks: &Hooks,
) -> bool
where
    R: Deref<Target = PortRuntime> + Clone + Send + Sync + 'static,
{
    let mut changed = false;
    for AnswerIn { invite, join } in answers {
        let shown = offers.iter().find(|offer| offer.id == invite);
        if !join {
            // Only this session's game hides it; Play together keeps it.
            let known = shown.is_some();
            locked(shared, |book| {
                book.dismissed.insert(invite.clone());
                if matches!(book.marks.get(&invite), Some(Mark::Failed { .. })) {
                    book.marks.remove(&invite);
                }
            });
            answered(
                ports,
                &invite,
                false,
                if known {
                    Ok("hidden")
                } else {
                    Err("NOT_OFFERED")
                },
            );
            changed = true;
            continue;
        }
        let Some(offer) = shown.filter(|offer| offer.state == "offered") else {
            // Not offered, already joining, or failed (the panel shows Dismiss only).
            answered(ports, &invite, true, Err("NOT_OFFERED"));
            continue;
        };
        let from = offer.from.clone();
        locked(shared, |book| {
            book.marks
                .insert(invite.clone(), Mark::Joining { from: from.clone() })
        });
        changed = true;
        let hub = Arc::clone(hub);
        let runtime = runtime.clone();
        let ports = ports.clone().with_op(Some(&nosblox_diag::new_id("ingame")));
        let shared = Arc::clone(shared);
        let hooks = hooks.clone();
        let session = session.to_owned();
        tauri::async_runtime::spawn(async move {
            let result = join_offer(
                &hub,
                runtime,
                ports.clone(),
                &invite,
                &session,
                timing,
                &hooks,
            )
            .await;
            locked(&shared, |book| {
                // A Join of a session that was replaced meanwhile shows nothing in the
                // new window.
                if book.session.as_deref() != Some(session.as_str()) {
                    return;
                }
                match result {
                    Ok(()) => {
                        book.marks.remove(&invite);
                    }
                    Err(code) => {
                        book.marks.insert(
                            invite.clone(),
                            Mark::Failed {
                                code,
                                at: Instant::now(),
                                from,
                            },
                        );
                    }
                }
            });
            answered(&ports, &invite, true, result.map(|()| "joined"));
        });
    }
    changed
}

/// The app's runtime as a handle a Join task can keep.
#[derive(Clone)]
struct AppRuntime(tauri::AppHandle);
impl Deref for AppRuntime {
    type Target = PortRuntime;
    fn deref(&self) -> &PortRuntime {
        self.0.state::<PortRuntime>().inner()
    }
}

/// When this app run started its first bridge (Unix ms): an answer file older than
/// that is a press from before the app (re)started, deleted unread (`answersSince`).
static APP_RUN: OnceLock<u64> = OnceLock::new();

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Starts the bridge unless one runs (after the app's own Play or Join).
pub(crate) fn ensure(app: &tauri::AppHandle) {
    if app.state::<PortRuntime>().start_ingame() {
        run(app);
    }
}

/// Starts the bridge whose claim the caller holds ([`PortRuntime::start_ingame`],
/// [`ports::claim_ingame`]).
pub(crate) fn run(app: &tauri::AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let hub = app.state::<Arc<SocialHub>>().inner().clone();
        bridge(
            &hub,
            AppRuntime(app.clone()),
            Ports::locate,
            Timing::default(),
            Hooks::app(),
        )
        .await;
    });
}

#[cfg(test)]
#[path = "ingame_tests.rs"]
mod tests;
