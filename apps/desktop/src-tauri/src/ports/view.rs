//! Allowlisted port status for the window and its watcher.

use super::*;
use nosblox_core::ports::{
    control::ConnectionState,
    join::JoinOutcome,
    session::{Lobby, SessionKind, SessionPresence},
};

/// What `port_status` acts on, read from its own view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SessionFacts {
    pub running: bool,
    pub host_lost: bool,
    pub id: Option<String>,
    pub kind: Option<String>,
    pub address: Option<String>,
    /// A running lobby host.
    pub hosting: bool,
    /// The lobby host's window plays in a friend's lobby (`session.connection`).
    pub away: bool,
    /// `session.connection.state` as the view shows it (`own`, `remote`, `menu`), or
    /// None when the view has no connection.
    pub window: Option<String>,
    /// `session.connection.server` as the view shows it.
    pub server: Option<String>,
    /// The CLI's `session.host.lobbyOpen` (backend only; never in the view).
    pub lobby_open: bool,
    pub lobby: Option<Lobby>,
    pub player: Option<u32>,
    pub join: Option<String>,
}

impl SessionFacts {
    pub(super) fn diagnostics(&self) -> crate::diag::PortSeen {
        crate::diag::PortSeen {
            running: self.running,
            session: self.id.clone(),
            kind: self.kind.clone(),
            address: self.address.clone(),
            window: self.window.clone(),
            join: self.join.clone(),
            rev: None,
        }
    }
}

impl From<SessionPresence> for SessionFacts {
    fn from(session: SessionPresence) -> Self {
        let hosting =
            session.running && !session.host_lost && session.kind == Some(SessionKind::LobbyHost);
        let mut facts = Self {
            running: session.running,
            host_lost: session.host_lost,
            id: session.id,
            kind: session.kind.map(|kind| {
                match kind {
                    SessionKind::Play => "play",
                    SessionKind::LobbyHost => "host",
                    SessionKind::Joiner => "join",
                }
                .into()
            }),
            address: session.address,
            hosting,
            lobby_open: session.running && session.host.is_some_and(|host| host.lobby_open),
            join: session.join.map(|join| {
                match join {
                    JoinOutcome::Joining => "joining",
                    JoinOutcome::Admitted => "admitted",
                    JoinOutcome::Failed { .. } => "failed",
                }
                .into()
            }),
            ..Self::default()
        };
        if hosting {
            facts.lobby = session.lobby;
            if let Some(connection) = session.connection {
                facts.away = connection.state == ConnectionState::Remote;
                facts.window = Some(
                    match connection.state {
                        ConnectionState::Own => "own",
                        ConnectionState::Remote => "remote",
                        ConnectionState::Menu => "menu",
                    }
                    .into(),
                );
                facts.server = connection.server;
                facts.player = connection.player;
            }
        }
        facts
    }
}

/// `session.connection` (`bo2rust-client-control/v1` `current.json`, read by the
/// CLI) is admitted when its state is known, its server a canonical IPv4 address (or
/// null on the menu) and its player a small number or null.
fn connection_admitted(
    state: Option<&str>,
    server: Option<Option<&str>>,
    player: Option<Option<u64>>,
) -> bool {
    let canonical = |text: &str| {
        text.parse::<SocketAddrV4>()
            .is_ok_and(|address| address.to_string() == text)
    };
    match (state, server, player) {
        (Some(state), Some(server), Some(player)) => {
            ["own", "remote", "menu"].contains(&state)
                && server.is_none_or(canonical)
                && (state == "menu" || server.is_some())
                && player.is_none_or(|player| player <= u64::from(u32::MAX))
        }
        _ => false,
    }
}

/// Outputs whose report and diff may reach the window (verification-and-tips.md 2.7).
const MAX_REPORTS: usize = 16;
/// Largest report or diff admitted, as JSON text.
pub(super) const MAX_REPORT_JSON: usize = 64 * 1024;
/// Largest `evidence` object admitted, as JSON text.
pub(super) const MAX_EVIDENCE_JSON: usize = 16 * 1024;
/// Longest name of a file listed as having no report (a port output path).
pub(super) const MAX_UNAVAILABLE_NAME: usize = 260;
/// Why a file has no report: the CLI's closed set (2.5), plus `too-large`.
pub(super) const UNAVAILABLE_REASONS: [&str; 6] = [
    "archive-not-cached",
    "runtime-not-built",
    "file-missing",
    "hash-mismatch",
    "too-large",
    "unreadable",
];

/// Source signature sentences (HX16): `SourceSignatureFact::lines` gives two, each
/// printable ASCII and about 110 bytes. The page bounds text at 300 characters.
const MAX_SOURCE_LINES: usize = 2;
const MAX_SOURCE_LINE: usize = 300;

/// `port-status` as the desktop's `PortStatus` (`types.ts`): the lobby host's
/// `host` and the ended session's `codeScan` stay in the CLI, and `session.join` is
/// one of the three `PortJoinState` shapes or null.
///
/// The verification members (2.7) are optional and copied in their own step after
/// the projection: `runtime.reports`, `runtime.diffs`, `runtime.unavailable` and
/// `evidence`. An absent or malformed member keeps its default and is never an error.
pub(crate) fn status_view(json: &str) -> Result<(String, SessionFacts), String> {
    let view = project(
        json,
        r#"{"package":null,"content":{"gameDir":null,"missing":[]},"runtime":{"rev":null,"built":false,"approved":false,"outputs":[],"reports":{},"diffs":{},"unavailable":[],"sourceSignature":[]},"prepared":{"imported":false,"complete":false,"seeded":false,"digest":null,"dropped":[]},"session":{"running":false,"id":null,"kind":null,"address":null,"join":null,"connection":null,"lobby":null},"evidence":null}"#,
        &[
            "/package",
            "/content/gameDir",
            "/content/missing",
            "/runtime/rev",
            "/runtime/built",
            "/runtime/approved",
            "/runtime/outputs",
            "/prepared/imported",
            "/prepared/complete",
            "/prepared/seeded",
            "/prepared/digest",
            "/prepared/dropped",
            "/session/running",
            "/session/id",
            "/session/kind",
            "/session/address",
        ],
    )?;
    let InvokeBody::Json(cli) = parse(json.into())? else {
        return Err("CLI_JSON: missing result".into());
    };
    let InvokeBody::Json(mut view) = parse(view)? else {
        return Err("CLI_JSON: missing result".into());
    };
    let state = cli.pointer("/session/join/state").and_then(|v| v.as_str());
    // `<ID>[:<arg>]`: printable ASCII, bounded (the CLI keeps `arg` to 128 characters).
    let failure = cli.pointer("/session/join/failure").filter(|failure| {
        failure.as_str().is_some_and(|failure| {
            (1..=256).contains(&failure.len()) && failure.bytes().all(|b| (0x20..0x7f).contains(&b))
        })
    });
    let join = match (state, failure) {
        (Some("joining"), _) => Some(r#"{"state":"joining"}"#),
        (Some("admitted"), _) => Some(r#"{"state":"admitted"}"#),
        (Some("failed"), Some(_)) => Some(r#"{"state":"failed","failure":""}"#),
        _ => None,
    };
    if let Some(template) = join {
        let InvokeBody::Json(mut join) = parse(template.into())? else {
            return Err("CLI_JSON: missing result".into());
        };
        if let (Some(failure), Some(slot)) = (failure, join.get_mut("failure")) {
            *slot = failure.clone();
        }
        view["session"]["join"] = join;
    }
    // Where a lobby host's window is: only while that session runs, and only the
    // three members the window reads.
    let connection = cli.pointer("/session/connection");
    let member = |name: &str| connection.map(|connection| &connection[name]);
    let server = member("server").and_then(|value| {
        if value.is_null() {
            Some(None)
        } else {
            value.as_str().map(Some)
        }
    });
    let player = member("player").and_then(|value| {
        if value.is_null() {
            Some(None)
        } else {
            value.as_u64().map(Some)
        }
    });
    let state = member("state").and_then(|value| value.as_str());
    if view["session"]["running"].as_bool() == Some(true)
        && view["session"]["kind"] == "host"
        && connection_admitted(state, server, player)
    {
        let InvokeBody::Json(mut shown) =
            parse(r#"{"state":null,"server":null,"player":null}"#.into())?
        else {
            return Err("CLI_JSON: missing result".into());
        };
        for name in ["state", "server", "player"] {
            if let Some(value) = member(name) {
                shown[name] = value.clone();
            }
        }
        view["session"]["connection"] = shown;
    }
    // Reports and diffs: only under the SHA-256 of a listed output, for at most 16
    // outputs, each an object of at most 64 KiB of JSON. The outputs are walked,
    // never the CLI's maps, so a key that matches no output is not even looked at.
    // Anything dropped shows in the window as "not available".
    let hashes: Vec<String> = view["runtime"]["outputs"]
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_REPORTS)
        .filter_map(|output| output["sha256"].as_str())
        .filter(|hash| lower_hex(hash, 64))
        .map(str::to_owned)
        .collect();
    for member in ["reports", "diffs"] {
        for hash in &hashes {
            let Some(found) = cli
                .pointer(&format!("/runtime/{member}/{hash}"))
                .filter(|found| found.is_object())
            else {
                continue;
            };
            // A report names its own bytes: one that names another hash is dropped.
            if member == "reports" && found["sha256"].as_str() != Some(hash.as_str()) {
                continue;
            }
            if text_of(found.clone()).is_ok_and(|text| text.len() <= MAX_REPORT_JSON) {
                view["runtime"][member][hash.as_str()] = found.clone();
            }
        }
    }
    // Files with no report: each entry rebuilt from `name`, `sha256` (null before
    // the runtime is built) and a known `reason`.
    for entry in cli
        .pointer("/runtime/unavailable")
        .and_then(|list| list.as_array())
        .into_iter()
        .flatten()
        .take(MAX_REPORTS)
    {
        let name = entry["name"].as_str().filter(|name| {
            !name.is_empty()
                && name.len() <= MAX_UNAVAILABLE_NAME
                && !name.chars().any(char::is_control)
        });
        let reason = entry["reason"]
            .as_str()
            .filter(|reason| UNAVAILABLE_REASONS.contains(reason));
        let hash = &entry["sha256"];
        let hashed = hash.is_null() || hash.as_str().is_some_and(|hash| lower_hex(hash, 64));
        let (Some(_), Some(_), true) = (name, reason, hashed) else {
            continue;
        };
        let InvokeBody::Json(mut shown) =
            parse(r#"{"name":null,"sha256":null,"reason":null}"#.into())?
        else {
            return Err("CLI_JSON: missing result".into());
        };
        shown["name"] = entry["name"].clone();
        shown["sha256"] = hash.clone();
        shown["reason"] = entry["reason"].clone();
        if let Some(list) = view["runtime"]["unavailable"].as_array_mut() {
            list.push(shown);
        }
    }
    // Evidence: only an object of at most 16 KiB of JSON.
    if let Some(evidence) = cli.get("evidence").filter(|found| found.is_object()) {
        if text_of(evidence.clone()).is_ok_and(|text| text.len() <= MAX_EVIDENCE_JSON) {
            view["evidence"] = evidence.clone();
        }
    }
    // HX16: the CLI's own plain sentences about the pinned commit's signature, shown
    // as text. At most two, each a printable ASCII line of at most 300 bytes; a bad
    // line is dropped on its own, and a longer list or a non-list gives none.
    let lines = cli
        .get("sourceSignatureLines")
        .and_then(|list| list.as_array())
        .filter(|list| list.len() <= MAX_SOURCE_LINES)
        .into_iter()
        .flatten()
        .filter(|line| {
            line.as_str().is_some_and(|line| {
                !line.is_empty()
                    && line.len() <= MAX_SOURCE_LINE
                    && line.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
            })
        });
    for line in lines {
        if let Some(list) = view["runtime"]["sourceSignature"].as_array_mut() {
            list.push(line.clone());
        }
    }
    let host_lost = view["session"]["running"] == true && cli["session"]["hostLost"] == true;
    if host_lost {
        view["session"]["hostLost"] = true.into();
        view["session"]["connection"] = serde_json::Value::Null;
    }
    let hosting =
        !host_lost && view["session"]["running"] == true && view["session"]["kind"] == "host";
    let lobby = hosting
        .then(|| {
            serde_json::from_value::<Lobby>(cli["session"]["lobby"].clone())
                .ok()
                .filter(Lobby::valid)
        })
        .flatten();
    view["session"]["lobby"] = serde_json::to_value(&lobby).map_err(core_error)?;
    let facts = SessionFacts {
        running: view["session"]["running"].as_bool() == Some(true),
        host_lost,
        id: view["session"]["id"].as_str().map(str::to_owned),
        kind: view["session"]["kind"].as_str().map(str::to_owned),
        address: view["session"]["address"].as_str().map(str::to_owned),
        hosting,
        lobby,
        join: view["session"]["join"]["state"].as_str().map(str::to_owned),
        player: view["session"]["connection"]["player"]
            .as_u64()
            .and_then(|value| u32::try_from(value).ok()),
        away: view["session"]["connection"]["state"] == "remote",
        window: view["session"]["connection"]["state"]
            .as_str()
            .map(str::to_owned),
        server: view["session"]["connection"]["server"]
            .as_str()
            .map(str::to_owned),
        lobby_open: !host_lost
            && view["session"]["running"].as_bool() == Some(true)
            && cli
                .pointer("/session/host/lobbyOpen")
                .and_then(|v| v.as_bool())
                == Some(true),
    };
    Ok((text_of(view)?, facts))
}

/// The status view as `port.status` shows it: no join code or token is in the view.
pub(crate) fn port_seen(view: &str) -> crate::diag::PortSeen {
    let Ok(InvokeBody::Json(view)) = parse(view.to_owned()) else {
        return crate::diag::PortSeen::default();
    };
    let text = |pointer: &str| {
        view.pointer(pointer)
            .and_then(|value| value.as_str())
            .map(str::to_owned)
    };
    crate::diag::PortSeen {
        running: view
            .pointer("/session/running")
            .and_then(|value| value.as_bool())
            == Some(true),
        session: text("/session/id"),
        kind: text("/session/kind"),
        address: text("/session/address"),
        window: text("/session/connection/state"),
        join: text("/session/join/state"),
        rev: text("/runtime/rev"),
    }
}
