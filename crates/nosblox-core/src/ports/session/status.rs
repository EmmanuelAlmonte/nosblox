//! Read-only preparation and session reports.

use super::*;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentStatus {
    pub game_dir: Option<PathBuf>,
    pub missing: Vec<String>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStatus {
    pub rev: String,
    pub built: bool,
    /// Compatibility field: the built outputs pass the runtime integrity checks.
    pub approved: bool,
    pub outputs: Vec<RuntimeOutput>,
}
/// A lobby host's state (JF2 step 6): the host window's connected marker appeared.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HostStatus {
    pub lobby_open: bool,
}

/// The latest session (`apps/desktop/src/api/types.ts` `PortSession`): the running
/// one, or the last one that ended (`running: false`), so a joiner's final outcome
/// and a session's code scan stay visible. All null before any session.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionPresence {
    pub running: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub host_lost: bool,
    pub id: Option<String>,
    pub kind: Option<SessionKind>,
    /// Play and lobby host: the server's address once it is ready; joiner: the
    /// invite's address once the window started.
    pub address: Option<String>,
    /// Lobby host only.
    pub host: Option<HostStatus>,
    /// Joiner only, once its window started (JF3).
    pub join: Option<JoinOutcome>,
    /// Lobby host and joiner, once the session ended: `clean` or `found: <files>`.
    pub code_scan: Option<String>,
    /// A running lobby host: where its window is connected (`control/current.json`,
    /// `bo2rust-client-control/v1`): its own lobby, a friend's, or the menu. Null
    /// until the window first reports it.
    pub connection: Option<Connection>,
    pub lobby: Option<Lobby>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortStatus {
    pub package: String,
    pub content: ContentStatus,
    pub runtime: RuntimeStatus,
    /// The rev-independent folder sessions launch from (`active/`).
    pub active: active::ActiveStatus,
    /// From the imported folder's receipt only (JF1).
    pub prepared: prepared::PreparedStatus,
    pub session: SessionPresence,
}

/// Read-only. Never creates the data folder or any session file.
pub fn port_status(
    package: &Package,
    data_dir: &Path,
    game_dir: Option<&Path>,
) -> Result<PortStatus> {
    let mut status = port_readiness(package, data_dir, game_dir)?;
    status.session = session_presence(package, data_dir)?;
    Ok(status)
}

/// Cacheable preparation and approval state. The running session is read separately.
pub fn port_readiness(
    package: &Package,
    data_dir: &Path,
    game_dir: Option<&Path>,
) -> Result<PortStatus> {
    let port = package
        .port
        .as_ref()
        .ok_or_else(|| Error::new("PORT_NOT_EXECUTABLE", "Not a port"))?;
    let layout = Layout::new(data_dir, &package.id)?;
    let verify = content_markers(port);
    let content = match game_dir {
        None => ContentStatus {
            game_dir: None,
            missing: verify.to_vec(),
        },
        Some(dir) => {
            let missing = checked_game_dir(Some(dir))
                .and_then(|root| content_missing(&root, verify))
                .unwrap_or_else(|_| verify.to_vec());
            ContentStatus {
                game_dir: Some(dir.to_owned()),
                missing,
            }
        }
    };
    let record = read_runtime(&layout, port).ok();
    let built = record
        .as_ref()
        .is_some_and(|record| verify_outputs(&layout, record).is_ok());
    let approved = built
        && record.as_ref().is_some_and(|record| {
            let artifacts: Vec<_> = record
                .outputs
                .iter()
                .map(|output| output_artifact(port, output))
                .collect();
            check_runtime_blocklist(data_dir, &artifacts).is_ok()
        });
    let active = active::status(
        &layout,
        &port.runtime.rev,
        record.as_ref().map(|record| record.outputs.as_slice()),
        active::client_bundle(&package.id, port).as_ref(),
    );
    Ok(PortStatus {
        package: package.id.clone(),
        content,
        runtime: RuntimeStatus {
            rev: port.runtime.rev.clone(),
            built,
            approved,
            outputs: record.map(|record| record.outputs).unwrap_or_default(),
        },
        active,
        prepared: prepared::status(&layout),
        session: SessionPresence::default(),
    })
}

fn content_markers(port: &Port) -> &[String] {
    port.content_modes
        .iter()
        .find(|mode| mode.id == CONTENT_MODE)
        .map_or(&[], |mode| mode.verify_files.as_slice())
}

/// Check only the declared minimum content files, not their bytes or runtime state.
pub fn verify_content_folder(package: &Package, dir: &Path) -> Result<bool> {
    let port = package
        .port
        .as_ref()
        .ok_or_else(|| Error::new("PORT_NOT_EXECUTABLE", "Not a port"))?;
    let verify = content_markers(port);
    Ok(!verify.is_empty() && content_missing(&checked_game_dir(Some(dir))?, verify)?.is_empty())
}

/// Read the status owned by the session host without scanning runtime outputs.
pub fn session_presence(package: &Package, data_dir: &Path) -> Result<SessionPresence> {
    view::presence(&Layout::new(data_dir, &package.id)?)
}
