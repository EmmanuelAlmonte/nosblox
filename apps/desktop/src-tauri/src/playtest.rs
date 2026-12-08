//! Opt-in development driver for the three real clients. Requests come from the
//! local operator's script over existing SSH accounts, with no network listener.
use crate::{
    ports::{self, JoinFrom, PortRuntime, Ports},
    social::SocialHub,
};
use nosblox_core::{ports::playtest::Role, util};
use nosblox_social::{signal::ReceivedInviteState, util::unix_now};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::Read,
    net::Ipv4Addr,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};

const LIMIT: u64 = 2048;
const PACKAGE: &str = "bo2rust";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    id: String,
    expires: u64,
    action: Action,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Action {
    Probe,
    Host {
        lan: Ipv4Addr,
        recipients: [String; 2],
        #[serde(default)]
        mode: MatchMode,
    },
    Guest {
        host: String,
        invite: String,
    },
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum MatchMode {
    #[default]
    Domination,
    FreeForAll,
}

fn hex(value: &str, size: usize) -> bool {
    value.len() == size
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn read_request(path: &Path) -> Option<Request> {
    let metadata = path.symlink_metadata().ok()?;
    if !metadata.is_file() || metadata.len() > LIMIT {
        let _ = fs::remove_file(path);
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    fs::remove_file(path).ok()?;
    let request: Request = serde_json::from_slice(&bytes).ok()?;
    let now = unix_now();
    (bytes.len() as u64 <= LIMIT
        && hex(&request.id, 32)
        && (now..=now.saturating_add(300)).contains(&request.expires))
    .then_some(request)
}

pub(crate) fn start(app: AppHandle) {
    let _ = std::thread::Builder::new()
        .name("live-playtest".into())
        .spawn(move || {
            let Ok(ports) = Ports::locate() else { return };
            let directory = ports.playtest_dir();
            let request = directory.join("request.json");
            loop {
                if let Some(Request { id, action, .. }) = read_request(&request) {
                    let result = tauri::async_runtime::block_on(run(&app, ports.clone(), action));
                    let report = match result {
                        Ok(report) => json!({"ok":true, "data":report}),
                        Err(error) => json!({"ok":false, "code":crate::diag::code_of(&error)}),
                    };
                    let _ = util::atomic_write(
                        &directory.join(format!("result-{id}.json")),
                        report.to_string().as_bytes(),
                    );
                }
                std::thread::sleep(Duration::from_millis(400));
            }
        });
}

async fn run(app: &AppHandle, ports: Ports, action: Action) -> Result<Value, String> {
    let hub = app.state::<Arc<SocialHub>>();
    let runtime = app.state::<PortRuntime>();
    let snapshot = hub
        .social_get()
        .await?
        .ok_or("PLAYTEST_IDENTITY: Missing test identity")?;
    if !snapshot.private_only {
        return Err("PLAYTEST_RELAY: Use the configured private test relay".into());
    }
    let looked = ports.clone();
    let status: Value = parse(&ports::off_runtime(move || looked.status(PACKAGE)).await?)?;
    if matches!(action, Action::Probe) {
        return Ok(json!({
            "owner":snapshot.owner,
            "session":status["session"],
            "approved":status["runtime"]["approved"],
            "rev":status["runtime"]["rev"],
        }));
    }
    if status.pointer("/session/running") != Some(&Value::Bool(false)) {
        return Err("PLAYTEST_BUSY: An existing game still owns the window".into());
    }
    match action {
        Action::Host {
            lan,
            recipients,
            mode,
        } => {
            if recipients[0] == recipients[1]
                || recipients.iter().any(|key| {
                    key == &snapshot.owner
                        || !hex(key, 64)
                        || !snapshot
                            .contacts
                            .iter()
                            .any(|contact| contact.pubkey == *key)
                })
            {
                return Err("PLAYTEST_CONTACTS: Select two distinct existing friends".into());
            }
            let role = match mode {
                MatchMode::Domination => Role::Host,
                MatchMode::FreeForAll => Role::HostFreeForAll,
            };
            let launch = launch(&hub, &runtime, ports, lan, role).await?;
            let mut invites = Vec::with_capacity(2);
            for recipient in recipients {
                let sent = hub.invite_send(recipient, PACKAGE.into(), None).await?;
                if sent.delivery.accepted_by.is_empty() {
                    return Err("PLAYTEST_INVITE: The relay did not accept the invite".into());
                }
                invites.push(sent.invite.0.invite_id);
            }
            Ok(json!({"launch":launch, "invites":invites}))
        }
        Action::Guest { host, invite } => {
            if !hex(&host, 64) || !hex(&invite, 32) {
                return Err("PLAYTEST_INVITE: Expected a host key and invite event ID".into());
            }
            wait_for_invite(&hub, &host, &invite, false).await?;
            let sent = hub.invite_respond(invite.clone(), true).await?;
            if sent.delivery.accepted_by.is_empty() {
                return Err("PLAYTEST_ACCEPT: The relay did not accept the response".into());
            }
            let launch = launch(
                &hub,
                &runtime,
                ports.clone(),
                Ipv4Addr::LOCALHOST,
                Role::Guest,
            )
            .await?;
            let session = launch["sessionId"]
                .as_str()
                .ok_or("PLAYTEST_SESSION: Missing ID")?;
            wait_for_invite(&hub, &host, &invite, true).await?;
            let joined = ports::join_from(
                &hub,
                &runtime,
                ports,
                invite,
                true,
                vec![],
                JoinFrom::Game(session.into()),
            )
            .await?;
            Ok(json!({"launch":launch, "joined":parse(&joined)?}))
        }
        Action::Probe => unreachable!("probe handled above"),
    }
}

async fn launch(
    hub: &Arc<SocialHub>,
    runtime: &PortRuntime,
    ports: Ports,
    lan: Ipv4Addr,
    role: Role,
) -> Result<Value, String> {
    parse(
        &ports::open_lobby_at(
            hub,
            runtime,
            ports,
            PACKAGE.into(),
            lan,
            "live-playtest",
            Some(role),
        )
        .await?,
    )
}

fn parse(text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|_| "PLAYTEST_JSON: Invalid port response".into())
}

async fn wait_for_invite(
    hub: &Arc<SocialHub>,
    host: &str,
    invite: &str,
    joinable: bool,
) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(45);
    loop {
        let (report, _) = hub.invites_sync_sent(false).await?;
        if let Some(entry) = report
            .invites
            .received
            .into_iter()
            .map(|v| v.invite)
            .find(|entry| entry.invite_id == invite)
        {
            if entry.host.to_hex() != host || entry.package_id != PACKAGE {
                return Err("PLAYTEST_INVITE: Incorrect sender or package".into());
            }
            match entry.state {
                ReceivedInviteState::Pending if !joinable => return Ok(()),
                ReceivedInviteState::Joinable { .. } if joinable => return Ok(()),
                ReceivedInviteState::Revoked
                | ReceivedInviteState::Declined
                | ReceivedInviteState::Expired => {
                    return Err("PLAYTEST_INVITE: The invite closed before admission".into());
                }
                _ => {}
            }
        }
        if Instant::now() >= deadline {
            return Err(if joinable {
                "PLAYTEST_DETAILS: Timed out waiting for join details"
            } else {
                "PLAYTEST_OFFER: Timed out waiting for the invite"
            }
            .into());
        }
        hub.inbox_pause(Duration::from_secs(1)).await;
    }
}
