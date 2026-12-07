//! The session host's read model. Readers combine it with process liveness so a
//! terminal or empty Job cannot keep reporting a connected window.

use super::*;
use std::io::ErrorKind;

const VIEW_FILE: &str = "session-view.json";
const VIEW_SCHEMA: &str = "nosblox-port-session-view/v1";
const LOBBY_SCHEMA: &str = "t6-lobby-state/v1";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LobbyPhase {
    Lobby,
    Match,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LobbyPlayer {
    pub seat: u32,
    pub name: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Lobby {
    pub phase: LobbyPhase,
    pub max: u8,
    pub host: Option<u32>,
    pub players: Vec<LobbyPlayer>,
}

impl Lobby {
    pub fn valid(&self) -> bool {
        let mut seats = BTreeSet::new();
        (1..=8).contains(&self.max)
            && self.players.len() <= usize::from(self.max)
            && self.players.iter().all(|player| {
                player.seat > 0
                    && seats.insert(player.seat)
                    && player_name(&player.name).as_deref() == Some(&player.name)
            })
            && self.host.is_none_or(|seat| seats.contains(&seat))
    }
}

fn read_lobby(dir: &Path, join_code: Option<&str>) -> Option<Lobby> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct GameLobby {
        schema: String,
        phase: LobbyPhase,
        max: u8,
        host: Option<u32>,
        players: Vec<LobbyPlayer>,
    }
    let bytes = control::read_control(&dir.join("lobby-state.json"))?;
    let doc = serde_json::from_slice::<GameLobby>(&bytes).ok()?;
    let lobby = Lobby {
        phase: doc.phase,
        max: doc.max,
        host: doc.host,
        players: doc.players,
    };
    (doc.schema == LOBBY_SCHEMA
        && lobby.valid()
        && !join_code.is_some_and(|code| {
            lobby
                .players
                .iter()
                .any(|p| secret::text_holds_code(&p.name, code))
        }))
    .then_some(lobby)
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Document {
    schema: String,
    host_pid: u32,
    presence: SessionPresence,
}

fn read(dir: &Path, id: &str, host_pid: u32) -> Option<SessionPresence> {
    let bytes = control::read_control(&dir.join(VIEW_FILE))?;
    let doc = serde_json::from_slice::<Document>(&bytes).ok()?;
    (doc.schema == VIEW_SCHEMA
        && doc.host_pid == host_pid
        && doc.presence.id.as_deref() == Some(id)
        && doc
            .presence
            .connection
            .as_ref()
            .is_none_or(Connection::valid)
        && doc.presence.lobby.as_ref().is_none_or(Lobby::valid))
    .then_some(doc.presence)
}

fn legacy(dir: &Path) -> bool {
    fs::symlink_metadata(dir.join(VIEW_FILE))
        .is_err_and(|error| error.kind() == ErrorKind::NotFound)
}

pub(crate) fn observed_connection(dir: &Path, id: &str, host_pid: u32) -> Option<Connection> {
    if legacy(dir) {
        return control::read_current(dir);
    }
    read(dir, id, host_pid).and_then(|view| view.connection)
}

/// A successful control command waits briefly for the host to make its observation
/// visible. The command acknowledgement still belongs to the game's status file.
pub(crate) fn wait_for_observation(dir: &Path, id: &str, host_pid: u32, seq: u32) {
    if legacy(dir) {
        return;
    }
    let deadline = Instant::now() + Duration::from_secs(1);
    while let Some(view) = read(dir, id, host_pid) {
        if !view.running
            || view
                .connection
                .is_some_and(|connection| connection.last_seq >= seq)
            || Instant::now() >= deadline
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn from_state(plan: &SessionPlan, state: &SessionState) -> SessionPresence {
    SessionPresence {
        running: !state.terminal(),
        id: Some(plan.session_id.clone()),
        kind: Some(plan.kind),
        address: state.server.clone(),
        host: (plan.kind == SessionKind::LobbyHost).then_some(HostStatus {
            lobby_open: state.lobby_open,
        }),
        join: state.join.clone(),
        code_scan: state.code_scan.clone(),
        ..SessionPresence::default()
    }
}

pub(super) fn presence(layout: &Layout) -> Result<SessionPresence> {
    let Some((id, dir)) = latest_session(layout)? else {
        return Ok(SessionPresence::default());
    };
    let Ok(plan) = load_plan(&layout.data_dir, &dir) else {
        return Ok(SessionPresence::default());
    };
    let state = read_state(&dir)
        .ok()
        .flatten()
        .unwrap_or_else(|| SessionState::starting(&plan));
    let running = !state.terminal() && active_processes(&plan, &dir)?.unwrap_or(0) > 0;
    let mut view = read(&dir, &id, state.host_pid)
        .filter(|view| view.kind == Some(plan.kind) && !state.terminal())
        .unwrap_or_else(|| {
            let mut view = from_state(&plan, &state);
            if running && plan.kind == SessionKind::LobbyHost && legacy(&dir) {
                view.connection = control::read_current(&dir);
            }
            view
        });
    view.running &= running;
    view.host_lost = view.running && ownership::host_lost(&dir)?;
    if view.host_lost {
        view.host = None;
    }
    if !view.running || view.host_lost {
        view.connection = None;
        view.lobby = None;
    }
    Ok(view)
}

/// Only the detached host constructs this publisher. Retrying a failed replace
/// leaves the last successful snapshot visible to readers.
#[cfg(any(windows, unix))]
#[derive(Default)]
pub(super) struct Publisher(Option<SessionPresence>);

#[cfg(any(windows, unix))]
impl Publisher {
    pub(super) fn refresh(
        &mut self,
        plan: &SessionPlan,
        state: &SessionState,
        join_code: Option<&str>,
    ) -> Result<Option<Connection>> {
        let mut view = from_state(plan, state);
        if view.running && plan.kind == SessionKind::LobbyHost {
            view.connection = control::read_current(&plan.session_dir);
            view.lobby = read_lobby(&plan.session_dir, join_code);
        }
        let connection = view.connection.clone();
        if self.0.as_ref() != Some(&view) {
            let doc = Document {
                schema: VIEW_SCHEMA.into(),
                host_pid: state.host_pid,
                presence: view,
            };
            util::atomic_write(
                &plan.session_dir.join(VIEW_FILE),
                &serde_json::to_vec(&doc)?,
            )?;
            self.0 = Some(doc.presence);
        }
        Ok(connection)
    }
}
