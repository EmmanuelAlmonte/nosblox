//! Native port commands for BO2Rust (docs/design/ports-m4.md, slices 1 and 2).
//!
//! The same shell-free CLI transport as the SkyCraft commands, admitted separately:
//! package `bo2rust` only, and only `port-status`, `prepare`, `launch`, `stop`,
//! `port-assets --import`, `port-invite` and `catalog` with the exact arguments of
//! the slice 1 and slice 2 contracts. The two folders the CLI needs (`--source`,
//! `--game-dir`) never come from the window per call: the player saves them once,
//! they are admitted as absolute, existing local folders, stored in the desktop's
//! own settings file under the data directory, and checked again at use. Native
//! approval stays a separate explicit step: `--approve-native` is added only when
//! the window sends back the exact outputs the player checked, and only if the CLI
//! still reports exactly those outputs.
//!
//! Slice 2 (P4.6): hosting picks this PC's RFC1918 address itself; the join code
//! lives only in `port-invite` output, the stored `port-lobby` descriptor and the
//! joiner's stdin request. None of them is returned to the window or copied into an
//! error: every port IPC body is rebuilt from the members the desktop types name.
pub(crate) mod internet;
mod view;
mod watcher;

pub(crate) use view::SessionFacts;
use view::{port_seen, status_view};
pub(crate) use watcher::{claim_ingame, run_watch, start_look};
#[cfg(test)]
use watcher::{look, watch, watch_with};
use watcher::{look_and_follow, spawn_watch, Opening};

use nosblox_core::{
    detect,
    ports::{queries, session},
};

use crate::{admit, bridge::CliBridge, social::SocialHub, spawn, spawn::Bound};
use nosblox_connect::{classify, AddressScope, Candidate, CandidateSource};
use nosblox_social::signal::{InstalledPackage, Join};
use std::{
    ffi::OsString,
    fmt,
    fs::{self, OpenOptions},
    io::{Read, Write},
    net::{IpAddr, Ipv4Addr, SocketAddrV4},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex, PoisonError,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::ipc::{InvokeBody, InvokeResponseBody, IpcResponse, Response};
use tauri::Manager;

/// The only package these commands run.
pub(crate) const PORT_PACKAGES: [&str; 1] = ["bo2rust"];
/// The one runnable port (ports-m4.md); its invites get automatic join details.
pub(crate) const PORT_PACKAGE: &str = "bo2rust";
const SETTINGS_FILE: &str = "port-folders.json";
const ACTIONS_LOG: &str = "port-actions.log";
/// About 2,000 lines; the previous ones stay in `port-actions.log.old`.
const ACTIONS_LOG_LIMIT: u64 = 128 * 1024;
const MAX_SETTINGS_BYTES: u64 = 16 * 1024;
/// One output the player checked: (path, size, sha256), as `port-status` lists it.
pub(crate) type Output = (String, u64, String);

/// Upper bounds per command. `prepare` builds the runtime and can take many minutes;
/// its whole process tree ends on timeout. `launch` returns once the session is up;
/// its session host must outlive the CLI.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bounds {
    pub status: Bound,
    pub prepare: Bound,
    pub import: Bound,
    pub launch: Bound,
    /// `port-switch`: the CLI waits at most 90 s for the window's final status.
    pub switch: Bound,
    pub stop: Bound,
    /// `remove`: moves the runtime and prepared folder (about 2 GiB) aside, then deletes them.
    pub remove: Bound,
    /// `release setup|approve|remove`: obtain (60 s fetch), unpack or hash up to 512 MiB.
    pub release: Bound,
    /// How old a shared `port-status` result may be and still be reused (`ports_share`).
    /// Zero shares only the call in flight.
    pub status_reuse: Duration,
    /// The same for `catalog <id>`: the manifest changes only with the catalog itself.
    pub manifest_reuse: Duration,
    #[cfg(test)]
    pub core_reads: bool,
}
impl Default for Bounds {
    fn default() -> Self {
        let bound = |minutes: u64, kill_tree: bool| Bound {
            timeout: Duration::from_secs(minutes * 60),
            kill_tree,
        };
        Self {
            status: bound(2, false),
            #[cfg(test)]
            core_reads: false,
            // A backstop just above the CLI's own 3 h build limit (slice 1A).
            prepare: bound(185, true),
            // The copy of a prepared folder (about 2 GiB) plus the CLI's own 300 s
            // verify bound (JF1); nothing it starts may outlive it.
            import: bound(30, true),
            // Host and join: verify (at most 300 s) plus the joiner's identity build
            // (at most 180 s), P4.6. Play runs the same verify first.
            launch: bound(10, false),
            // Above the CLI's own 90 s join wait (`bo2rust-client-control/v1`).
            switch: bound(2, false),
            stop: bound(2, false),
            // Nothing these start may outlive them.
            remove: bound(30, true),
            release: bound(30, true),
            // Fixture tests change the fake CLI's state between reads and count its
            // calls: they share only the call in flight unless a test sets a window.
            status_reuse: if cfg!(test) {
                Duration::ZERO
            } else {
                STATUS_REUSE
            },
            manifest_reuse: if cfg!(test) {
                Duration::ZERO
            } else {
                MANIFEST_REUSE
            },
        }
    }
}

/// A `port-status` result this young serves every caller (the page, the invite lists'
/// port check, presence, the join path); the window's own read cache keeps 2 s too.
/// The session watcher accepts one as old as its own period ([`watch`]).
pub(crate) const STATUS_REUSE: Duration = Duration::from_secs(2);
/// `catalog bo2rust` (presence title, package version for the port check).
pub(crate) const MANIFEST_REUSE: Duration = Duration::from_secs(60);

pub(crate) fn port_package(package: &str) -> Result<&'static str, String> {
    PORT_PACKAGES
        .into_iter()
        .find(|known| *known == package)
        .ok_or_else(|| "UNSUPPORTED_PACKAGE: only BO2Rust can be built and run here".into())
}

/// A folder the player chose: an admitted absolute local path (see
/// `admit::local_path`) that exists now and is a directory.
pub(crate) fn port_folder(raw: &str) -> Result<PathBuf, String> {
    let path = admit::local_path(raw)?;
    existing_dir(&path)?;
    Ok(path)
}

fn existing_dir(path: &Path) -> Result<(), String> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => Ok(()),
        Ok(_) => Err(format!(
            "FOLDER_REQUIRED: {} is a file. Choose its folder instead",
            path.display()
        )),
        Err(_) => Err(format!(
            "FOLDER_MISSING: {} was not found on this PC. Choose the folder again",
            path.display()
        )),
    }
}

/// `port-status <package> [--game-dir <p>] --json`.
pub(crate) fn status_args(package: &str, game_dir: Option<&Path>) -> Result<Vec<OsString>, String> {
    let mut args: Vec<OsString> = vec!["port-status".into(), port_package(package)?.into()];
    if let Some(dir) = game_dir {
        existing_dir(dir)?;
        args.extend(["--game-dir".into(), dir.into()]);
    }
    args.push("--json".into());
    Ok(args)
}

/// Build and verify the pinned local source.
pub(crate) fn prepare_args(package: &str, source: &Path) -> Result<Vec<OsString>, String> {
    let package = port_package(package)?;
    existing_dir(source)?;
    Ok(vec![
        "prepare".into(),
        package.into(),
        "--source".into(),
        source.into(),
        "--json".into(),
    ])
}

/// `launch <package> --yes [--game-dir <p>] --json`.
pub(crate) fn launch_args(
    package: &str,
    game_dir: Option<&Path>,
    _confirmed: bool,
) -> Result<Vec<OsString>, String> {
    let package = port_package(package)?;
    let mut args: Vec<OsString> = vec!["launch".into(), package.into(), "--yes".into()];
    if let Some(dir) = game_dir {
        existing_dir(dir)?;
        args.extend(["--game-dir".into(), dir.into()]);
    }
    args.push("--json".into());
    Ok(args)
}

/// Adds `--player-name=<name>` before the trailing `--json` (ports-m4.md SD12,
/// 2026-11-30): one argument, so a name starting with `-` is never read as a flag. The
/// CLI cleans the name; a blank one is left out and the seat name stays.
pub(crate) fn with_player_name(mut args: Vec<OsString>, name: Option<&str>) -> Vec<OsString> {
    if let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) {
        let at = args
            .iter()
            .position(|arg| arg == "--json")
            .unwrap_or(args.len());
        args.insert(at, format!("--player-name={name}").into());
    }
    args
}

/// The player's own nosblox name, as friends see it: the profile's display name, else
/// its name (Settings → Profile). None without an identity or a profile name.
pub(crate) async fn own_player_name(hub: &Arc<SocialHub>) -> Option<String> {
    let profile = hub.social_get().await.ok().flatten()?.own_profile?;
    profile.display_name.or(profile.name)
}

/// `stop <package> --json`.
pub(crate) fn stop_args(package: &str) -> Result<Vec<OsString>, String> {
    Ok(vec![
        "stop".into(),
        port_package(package)?.into(),
        "--json".into(),
    ])
}

/// `port-assets <package> --import <folder> [--game-dir <p>] --yes --json` (JF1).
pub(crate) fn import_args(
    package: &str,
    source: &Path,
    game_dir: Option<&Path>,
    confirmed: bool,
) -> Result<Vec<OsString>, String> {
    let package = port_package(package)?;
    if !confirmed {
        return Err("CONFIRMATION_REQUIRED: confirm the import first".into());
    }
    existing_dir(source)?;
    let mut args: Vec<OsString> = vec![
        "port-assets".into(),
        package.into(),
        "--import".into(),
        source.into(),
    ];
    if let Some(dir) = game_dir {
        existing_dir(dir)?;
        args.extend(["--game-dir".into(), dir.into()]);
    }
    args.extend(["--yes".into(), "--json".into()]);
    Ok(args)
}

/// `remove <package> --yes [--remove-saves] --json` (P4.4, P4.6): deletes the runtime and
/// the prepared folder; saves stay unless the player chose `remove_saves`. Session logs
/// and native approvals always stay.
pub(crate) fn remove_args(
    package: &str,
    confirmed: bool,
    remove_saves: bool,
) -> Result<Vec<OsString>, String> {
    let package = port_package(package)?;
    if !confirmed {
        return Err("CONFIRMATION_REQUIRED: confirm the removal first".into());
    }
    let mut args: Vec<OsString> = vec!["remove".into(), package.into(), "--yes".into()];
    if remove_saves {
        args.push("--remove-saves".into());
    }
    args.push("--json".into());
    Ok(args)
}

/// A catalog entry for the `release` commands (ports-m4.md, "Amendment: pinned
/// releases"): the CLI's own id rule (ASCII lower-case letters, digits and `-`, at
/// most 80), and never a leading `-`, so an id can never read as a flag. Whether the
/// entry is a listed pinned release is the CLI's decision.
pub(crate) fn release_package(package: &str) -> Result<&str, String> {
    if package.is_empty()
        || package.len() > 80
        || package.starts_with('-')
        || !package
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err("UNSUPPORTED_PACKAGE: not a catalog entry id".into());
    }
    Ok(package)
}

/// `release plan <id> --json`. Read-only: it writes nothing and fetches nothing.
pub(crate) fn release_plan_args(package: &str) -> Result<Vec<OsString>, String> {
    Ok(vec![
        "release".into(),
        "plan".into(),
        release_package(package)?.into(),
        "--json".into(),
    ])
}

/// `release setup <id> --yes [--approve-download] --json`. `--approve-download` only
/// when the player agreed to the download the plan lists; the CLI binds no digest here.
pub(crate) fn release_setup_args(
    package: &str,
    confirmed: bool,
    approve_download: bool,
) -> Result<Vec<OsString>, String> {
    let package = release_package(package)?;
    if !confirmed {
        return Err("CONFIRMATION_REQUIRED: confirm the set-up first".into());
    }
    let mut args: Vec<OsString> = vec![
        "release".into(),
        "setup".into(),
        package.into(),
        "--yes".into(),
    ];
    if approve_download {
        args.push("--approve-download".into());
    }
    args.push("--json".into());
    Ok(args)
}

/// `release approve <id> --expect-plan <digest> --yes --json`: approves exactly the
/// plan the player saw; the CLI refuses any other digest (`PLAN_CHANGED`).
pub(crate) fn release_approve_args(
    package: &str,
    expect_plan: &str,
    confirmed: bool,
) -> Result<Vec<OsString>, String> {
    let package = release_package(package)?;
    if !confirmed {
        return Err("CONFIRMATION_REQUIRED: confirm the approval first".into());
    }
    Ok(vec![
        "release".into(),
        "approve".into(),
        package.into(),
        "--expect-plan".into(),
        crate::bridge::reviewed_digest(expect_plan.to_owned())?,
        "--yes".into(),
        "--json".into(),
    ])
}

/// `release remove <id> --yes --json`: deletes nosblox's own release folder only.
pub(crate) fn release_remove_args(package: &str, confirmed: bool) -> Result<Vec<OsString>, String> {
    let package = release_package(package)?;
    if !confirmed {
        return Err("CONFIRMATION_REQUIRED: confirm the removal first".into());
    }
    Ok(vec![
        "release".into(),
        "remove".into(),
        package.into(),
        "--yes".into(),
        "--json".into(),
    ])
}

fn no_lan_address() -> String {
    "NO_LAN_ADDRESS: This PC has no home-network address, so friends can't reach it".into()
}

/// `launch <package> --host --lan-address <ip> --yes [--game-dir <p>] --json` (JF2).
/// The desktop hosts only on an RFC1918 address; loopback is for the CLI and
/// the playtest guest's private local lobby (SD5).
#[cfg(test)]
pub(crate) fn host_args(
    package: &str,
    lan: Ipv4Addr,
    game_dir: Option<&Path>,
    confirmed: bool,
) -> Result<Vec<OsString>, String> {
    host_args_for(package, lan, game_dir, confirmed, None)
}

fn host_args_for(
    package: &str,
    lan: Ipv4Addr,
    game_dir: Option<&Path>,
    _confirmed: bool,
    playtest: Option<nosblox_core::ports::playtest::Role>,
) -> Result<Vec<OsString>, String> {
    use nosblox_core::ports::playtest::Role;

    let package = port_package(package)?;
    let private = classify(IpAddr::V4(lan)) == AddressScope::Private;
    if match playtest {
        Some(Role::Guest) => lan != Ipv4Addr::LOCALHOST,
        None | Some(Role::Host | Role::HostFreeForAll) => !private,
    } {
        return Err(no_lan_address());
    }
    let mut args: Vec<OsString> = vec![
        "launch".into(),
        package.into(),
        "--host".into(),
        "--lan-address".into(),
        lan.to_string().into(),
        "--yes".into(),
    ];
    if let Some(dir) = game_dir {
        existing_dir(dir)?;
        args.extend(["--game-dir".into(), dir.into()]);
    }
    args.push("--json".into());
    if let Some(role) = playtest {
        args.push(format!("--playtest={}", role.as_str()).into());
    }
    Ok(args)
}

/// `port-switch bo2rust --join|--home|--leave --json` (SD13): moves the running
/// lobby host's window. A join's request goes on stdin only (SD9).
pub(crate) fn switch_args(op: &str) -> Result<Vec<OsString>, String> {
    let flag = match op {
        "join" => "--join",
        "home" => "--home",
        "leave" => "--leave",
        _ => return Err("UNKNOWN_SWITCH: choose join, home or leave".into()),
    };
    Ok(vec![
        "port-switch".into(),
        PORT_PACKAGE.into(),
        flag.into(),
        "--json".into(),
    ])
}

/// `port-invite <package> --json` (JF2). Its output holds the join code; only this
/// backend reads it (SD8).
pub(crate) fn invite_args(package: &str) -> Result<Vec<OsString>, String> {
    Ok(vec![
        "port-invite".into(),
        port_package(package)?.into(),
        "--json".into(),
    ])
}

/// `port-ingame bo2rust --json` (SD15): the in-game offers go on stdin
/// (`nosblox-port-ingame/v1`); the answers and the window's connection come back.
pub(crate) fn ingame_args() -> Vec<OsString> {
    vec!["port-ingame".into(), PORT_PACKAGE.into(), "--json".into()]
}

/// `catalog <package>`: the port's manifest as written (version and repo).
pub(crate) fn catalog_args(package: &str) -> Result<Vec<OsString>, String> {
    Ok(vec!["catalog".into(), port_package(package)?.into()])
}

/// SD5: the address the lobby binds. Only the routing lookup's RFC1918 IPv4
/// candidate counts (`nosblox_connect::lan_candidates`, the primary outbound
/// interface): never loopback, CGNAT 100.64/10, link-local, IPv6 or an IPv4-mapped
/// IPv6 address, and never another adapter found by other means.
pub(crate) fn lan_address(candidates: &[Candidate]) -> Result<Ipv4Addr, String> {
    candidates
        .iter()
        .find_map(|candidate| match candidate.addr.ip() {
            IpAddr::V4(ip)
                if candidate.source == CandidateSource::RoutingLookup
                    && classify(IpAddr::V4(ip)) == AddressScope::Private =>
            {
                Some(ip)
            }
            _ => None,
        })
        .ok_or_else(no_lan_address)
}

/// The leading `CODE` of a CLI error (`CODE: message`), else a generic code.
pub(crate) fn error_code(error: &str) -> &str {
    let code = error.split_once(':').map_or("", |(code, _)| code);
    let valid = (3..=64).contains(&code.len())
        && code.starts_with(|c: char| c.is_ascii_uppercase())
        && code
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
    if valid {
        code
    } else {
        "CLI_FAILED"
    }
}

/// Whether `text` holds the join code in any form the code scan knows: canonical,
/// grouped in fives with `-`, and any letter case (ports-m4.md "Stop and cleanup").
pub(crate) fn holds_code(text: &str, code: &str) -> bool {
    if code.is_empty() {
        return false;
    }
    let code = code.to_ascii_uppercase();
    let grouped = code
        .as_bytes()
        .chunks(5)
        .map(String::from_utf8_lossy)
        .collect::<Vec<_>>()
        .join("-");
    let text = text.to_ascii_uppercase();
    text.contains(&code) || text.contains(&grouped)
}

/// An error from the run that carried the join request, without the code: the CLI
/// never quotes its stdin, and this keeps that true even if it did.
pub(crate) fn scrub(error: &str, code: &str) -> String {
    if holds_code(error, code) {
        format!(
            "{}: Joining failed. The session log has the details",
            error_code(error)
        )
    } else {
        error.to_owned()
    }
}

/// The friend's request for `launch --join-stdin` (`nosblox-port-join/v1`, JF3),
/// built only from a stored `port-lobby` descriptor. It holds the join code: `Debug`
/// shows neither, and errors of the run that carries it are scrubbed of the code.
pub(crate) struct JoinRequest {
    payload: Vec<u8>,
    code: String,
}
impl fmt::Debug for JoinRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JoinRequest { .. }")
    }
}
impl JoinRequest {
    pub(crate) fn payload(&self) -> &[u8] {
        &self.payload
    }
    pub(crate) fn code(&self) -> &str {
        &self.code
    }
}

/// `{"schema":"nosblox-port-join/v1","rev","prepared","invite":{t6-join-invite/v1}}`,
/// at most 4 KiB. Refusals never quote the descriptor.
/// Without an invite ID (tests; every join names its invite through [`join_request_for`]).
#[cfg(test)]
pub(crate) fn join_request(join: &Join) -> Result<JoinRequest, String> {
    join_request_for(join, None)
}

/// [`join_request`] naming the Nostr invite it answers (`"inviteId"`, diagnostics.md
/// section 3): the CLI, its session host and BO2Rust's control `trace` then log the
/// invite as `corr`. An ID that does not fit `[A-Za-z0-9._:-]{1,96}` is left out.
pub(crate) fn join_request_for(
    join: &Join,
    invite_id: Option<&str>,
) -> Result<JoinRequest, String> {
    let damaged = || "INVITE_INVALID: This invite's join details are damaged".to_string();
    join.validate().map_err(|_| damaged())?;
    let Join::PortLobby {
        host,
        port,
        code,
        protocol,
        rev,
        prepared,
    } = join
    else {
        return Err(damaged());
    };
    // `validate` admits only a dotted-quad IPv4 host, Crockford code characters and
    // lowercase hex, and the invite ID is checked to `[A-Za-z0-9._:-]`, so no value
    // needs JSON escaping.
    let invite_id = invite_id
        .filter(|id| crate::diag::valid_op(id))
        .map(|id| format!(r#","inviteId":"{id}""#))
        .unwrap_or_default();
    let payload = format!(
        r#"{{"schema":"nosblox-port-join/v1","rev":"{rev}","prepared":"{prepared}","invite":{{"schema":"t6-join-invite/v1","address":"{host}:{port}","code":"{code}","protocol":{protocol}}}{invite_id}}}"#
    )
    .into_bytes();
    if payload.len() > spawn::MAX_STDIN_BYTES {
        return Err(damaged());
    }
    Ok(JoinRequest {
        payload,
        code: code.clone(),
    })
}

/// The running lobby host's join details from `port-invite` output (JF2) as the M3
/// `port-lobby` join (D8). The output holds the code, so every refusal is one fixed
/// message and nothing of it reaches an error string.
pub(crate) fn lobby_join(output: &str) -> Result<Join, String> {
    let refused = || "PORT_INVITE: the running lobby's join details could not be read".to_string();
    let InvokeBody::Json(value) = parse(output.into()).map_err(|_| refused())? else {
        return Err(refused());
    };
    let text = |pointer: &str| {
        value
            .pointer(pointer)
            .and_then(|value| value.as_str())
            .map(str::to_owned)
    };
    if text("/schema").as_deref() != Some("nosblox-port-invite/v1")
        || text("/invite/schema").as_deref() != Some("t6-join-invite/v1")
    {
        return Err(refused());
    }
    let address: SocketAddrV4 = text("/invite/address")
        .and_then(|address| address.parse().ok())
        .ok_or_else(refused)?;
    let protocol = value
        .pointer("/invite/protocol")
        .and_then(|value| value.as_u64())
        .and_then(|value| u16::try_from(value).ok())
        .ok_or_else(refused)?;
    let join = Join::PortLobby {
        host: address.ip().to_string(),
        port: address.port(),
        code: text("/invite/code").ok_or_else(refused)?,
        protocol,
        rev: text("/rev").ok_or_else(refused)?,
        prepared: text("/prepared").ok_or_else(refused)?,
    };
    // D8 admits only an RFC1918 host: a loopback lobby never enters a descriptor (SD5).
    join.validate().map_err(|_| refused())?;
    Ok(join)
}

/// This PC's BO2Rust for the port check (P4.6 `CliPackages::installed`): runtime
/// built and approved, prepared folder imported and complete. The package entry
/// carries the manifest version and no SHA-256; rev and digest are for SD7.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PortInstall {
    pub package: InstalledPackage,
    pub rev: String,
    pub digest: String,
}

pub(crate) fn lower_hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// From `port-status` JSON (receipt facts only) and the manifest version.
pub(crate) fn port_install(status: &str, version: &str) -> Result<Option<PortInstall>, String> {
    let InvokeBody::Json(value) = parse(status.into())? else {
        return Err("CLI_JSON: missing result".into());
    };
    let flag = |pointer: &str| value.pointer(pointer).and_then(|v| v.as_bool()) == Some(true);
    let hex = |pointer: &str, length: usize| {
        value
            .pointer(pointer)
            .and_then(|v| v.as_str())
            .filter(|v| lower_hex(v, length))
            .map(str::to_owned)
    };
    let ready = flag("/runtime/built")
        && flag("/runtime/approved")
        && flag("/prepared/imported")
        && flag("/prepared/complete");
    let (Some(rev), Some(digest)) = (hex("/runtime/rev", 40), hex("/prepared/digest", 64)) else {
        return Ok(None);
    };
    Ok(ready.then(|| PortInstall {
        package: InstalledPackage {
            package_id: PORT_PACKAGE.into(),
            version: version.into(),
            sha256: None,
        },
        rev,
        digest,
    }))
}

/// Copies only `members` (JSON pointers) of the CLI's `json` into `template`, so no
/// other member the CLI prints reaches the window.
fn project(json: &str, template: &str, members: &[&str]) -> Result<String, String> {
    let InvokeBody::Json(cli) = parse(json.into())? else {
        return Err("CLI_JSON: missing result".into());
    };
    let InvokeBody::Json(mut view) = parse(template.into())? else {
        return Err("CLI_JSON: missing result".into());
    };
    for member in members {
        let value = cli
            .pointer(member)
            .ok_or_else(|| format!("CLI_JSON: the CLI result has no {member}"))?;
        *view
            .pointer_mut(member)
            .ok_or_else(|| format!("CLI_JSON: no {member} in the view"))? = value.clone();
    }
    text_of(view)
}

fn text_of(value: impl IpcResponse) -> Result<String, String> {
    match value.body() {
        Ok(InvokeResponseBody::Json(text)) => Ok(text),
        _ => Err("CLI_JSON: the result could not be encoded".into()),
    }
}

/// The session ID of a `switch_view` result.
fn switched_session(view: &str) -> Option<String> {
    match parse(view.to_owned()) {
        Ok(InvokeBody::Json(view)) => view["sessionId"].as_str().map(str::to_owned),
        _ => None,
    }
}

/// `launch --host --json`: `{package, sessionId, address}` (`PortHostResult`).
pub(crate) fn host_view(json: &str) -> Result<String, String> {
    project(
        json,
        r#"{"package":null,"sessionId":null,"address":null}"#,
        &["/package", "/sessionId", "/address"],
    )
}

/// `port-switch --json` → `PortSwitchResult` `{package, sessionId, op, state, server}`;
/// a join adds the invite the backend joined (the CLI does not know it).
pub(crate) fn switch_view(json: &str, invite_id: Option<&str>) -> Result<String, String> {
    let view = project(
        json,
        r#"{"package":null,"sessionId":null,"op":null,"state":null,"server":null}"#,
        &["/package", "/sessionId", "/op", "/state", "/server"],
    )?;
    let InvokeBody::Json(mut view) = parse(view)? else {
        return Err("CLI_JSON: missing result".into());
    };
    let known = ["join", "home", "leave"].contains(&view["op"].as_str().unwrap_or_default())
        && ["admitted", "left"].contains(&view["state"].as_str().unwrap_or_default())
        && view["sessionId"].as_str().is_some_and(|id| !id.is_empty())
        && (view["server"].is_null()
            || view["server"].as_str().is_some_and(|text| {
                text.parse::<SocketAddrV4>()
                    .is_ok_and(|address| address.to_string() == text)
            }));
    if !known {
        return Err("CLI_JSON: the switch result is not one the window knows".into());
    }
    if let Some(invite) = invite_id {
        let InvokeBody::Json(invite) = parse(text_of(invite)?)? else {
            return Err("CLI_JSON: missing result".into());
        };
        view["inviteId"] = invite;
    }
    text_of(view)
}

/// `prepare --json` as the desktop's `PortPrepareResult`: exactly `package`, `rev`,
/// `runtimeDir`, `outputs` and `approved`. The reports, diffs and evidence the CLI
/// adds to this output stop here: the window reads them from `port_status` only
/// (verification-and-tips.md 2.7, audit gap G20).
pub(crate) fn prepare_view(json: &str) -> Result<String, String> {
    project(
        json,
        r#"{"package":null,"rev":null,"runtimeDir":null,"outputs":[],"approved":false}"#,
        &["/package", "/rev", "/runtimeDir", "/outputs", "/approved"],
    )
}

/// `stop --json`: `{package, stopped, exits}` (`PortStopResult`).
pub(crate) fn stop_view(json: &str) -> Result<String, String> {
    project(
        json,
        r#"{"package":null,"stopped":false,"exits":[]}"#,
        &["/package", "/stopped", "/exits"],
    )
}

/// `port-assets --import --json`: `{package, prepared}` (`PortImportResult`).
pub(crate) fn import_view(json: &str) -> Result<String, String> {
    project(
        json,
        r#"{"package":null,"prepared":{"imported":false,"complete":false,"seeded":false,"digest":null,"dropped":[]}}"#,
        &[
            "/package",
            "/prepared/imported",
            "/prepared/complete",
            "/prepared/seeded",
            "/prepared/digest",
            "/prepared/dropped",
        ],
    )
}

/// `remove --json` (`PortRemoveResult`): `{package, removed, kept, leftovers}`.
pub(crate) fn remove_view(json: &str) -> Result<String, String> {
    project(
        json,
        r#"{"package":null,"removed":[],"kept":[],"leftovers":[]}"#,
        &["/package", "/removed", "/kept", "/leftovers"],
    )
}

/// Largest `release plan` JSON the window gets: a plan lists every file to approve
/// and every file a fresh unpack deletes, each bounded by the CLI.
pub(crate) const MAX_RELEASE_PLAN_JSON: usize = 2 * 1024 * 1024;

/// `release plan --json` (`ReleasePlan`, types.ts): exactly the members the consent
/// screen shows. The run target's absolute paths and the schema stay in the CLI.
pub(crate) fn release_plan_view(json: &str) -> Result<String, String> {
    if json.len() > MAX_RELEASE_PLAN_JSON {
        return Err("RELEASE_PLAN_BOUND: the plan is larger than 2 MiB".into());
    }
    project(
        json,
        r#"{"package":null,"version":null,"title":null,"entryKind":null,"licenceSpdx":null,"repo":null,"stage":null,"obtain":[],"unpack":[],"run":{"exe":null,"args":[],"userFiles":[]},"approvalsKnown":false,"approvals":[],"writes":[],"keeps":[],"runtimeDownloads":null,"setupReplaces":[],"digest":null,"remove":null}"#,
        &[
            "/package",
            "/version",
            "/title",
            "/entryKind",
            "/licenceSpdx",
            "/repo",
            "/stage",
            "/obtain",
            "/unpack",
            "/run/exe",
            "/run/args",
            "/run/userFiles",
            "/approvalsKnown",
            "/approvals",
            "/writes",
            "/keeps",
            "/runtimeDownloads",
            "/setupReplaces",
            "/digest",
            "/remove",
        ],
    )
}

/// `release setup --json` (`ReleaseSetupResult`): what was unpacked and replaced, and
/// the plan after it (its digest is the next consent's). The paths of the files the
/// CLI imported (the player's Downloads) stay in the CLI.
pub(crate) fn release_setup_view(json: &str) -> Result<String, String> {
    let view = project(
        json,
        r#"{"package":null,"setup":{"unpacked":[],"replaced":[],"leftovers":[]},"plan":null}"#,
        &[
            "/package",
            "/setup/unpacked",
            "/setup/replaced",
            "/setup/leftovers",
        ],
    )?;
    let InvokeBody::Json(cli) = parse(json.into())? else {
        return Err("CLI_JSON: missing result".into());
    };
    let plan = text_of(
        cli.get("plan")
            .cloned()
            .ok_or_else(|| "CLI_JSON: the CLI result has no /plan".to_string())?,
    )?;
    let InvokeBody::Json(plan) = parse(release_plan_view(&plan)?)? else {
        return Err("CLI_JSON: missing result".into());
    };
    let InvokeBody::Json(mut view) = parse(view)? else {
        return Err("CLI_JSON: missing result".into());
    };
    view["plan"] = plan;
    text_of(view)
}

/// `release approve --json` (`ReleaseApproveResult`): `{package, digest, approved}`.
pub(crate) fn release_approve_view(json: &str) -> Result<String, String> {
    project(
        json,
        r#"{"package":null,"digest":null,"approved":[]}"#,
        &["/package", "/digest", "/approved"],
    )
}

/// `release remove --json` (`ReleaseRemoveResult`): `{package, removed, keep, leftovers}`.
pub(crate) fn release_remove_view(json: &str) -> Result<String, String> {
    project(
        json,
        r#"{"package":null,"removed":null,"keep":[],"leftovers":[]}"#,
        &["/package", "/removed", "/keep", "/leftovers"],
    )
}

/// The `setupReplaces` of a plan, sorted: the files a fresh unpack deletes.
pub(crate) fn setup_replaces(plan: &str) -> Result<Vec<String>, String> {
    let InvokeBody::Json(value) = parse(plan.into())? else {
        return Err("CLI_JSON: missing result".into());
    };
    let mut replaces = value["setupReplaces"]
        .as_array()
        .ok_or_else(|| "CLI_JSON: the plan lists no setupReplaces".to_string())?
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::to_owned)
                .ok_or_else(|| "CLI_JSON: the plan lists no setupReplaces".to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    replaces.sort();
    Ok(replaces)
}

fn plan_changed() -> String {
    "PLAN_CHANGED: the files set-up would delete are not the ones you saw. Review the plan again"
        .into()
}

pub(crate) fn parse(text: String) -> Result<InvokeBody, String> {
    Ok(InvokeBody::Json(
        InvokeResponseBody::Json(text)
            .deserialize()
            .map_err(|e| format!("CLI_JSON: {e}"))?,
    ))
}

/// Folders saved for one port. Stored as
/// `{"version":1,"bo2rust":{"source":string|null,"gameDir":string|null}}`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Folders {
    pub source: Option<PathBuf>,
    pub game_dir: Option<PathBuf>,
}

fn settings_error() -> String {
    "PORT_SETTINGS: your saved BO2Rust folders could not be read. Choose them again".into()
}
fn io_error() -> String {
    "IO: your BO2Rust folders could not be saved".into()
}
fn json_string(value: Option<&Path>) -> Result<String, String> {
    let InvokeResponseBody::Json(text) = value
        .map(|path| path.to_string_lossy().into_owned())
        .body()
        .map_err(|_| io_error())?
    else {
        return Err(io_error());
    };
    Ok(text)
}

impl Folders {
    /// A missing file is no folders. Saved paths are admitted again; a saved path that
    /// no longer passes admission is dropped, so the player chooses it again.
    pub(crate) fn load(path: &Path) -> Result<Self, String> {
        let mut file = match fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default())
            }
            Err(_) => return Err(settings_error()),
        };
        let metadata = file.metadata().map_err(|_| settings_error())?;
        if !metadata.is_file() || metadata.len() > MAX_SETTINGS_BYTES {
            return Err(settings_error());
        }
        let mut text = String::new();
        (&mut file)
            .take(MAX_SETTINGS_BYTES + 1)
            .read_to_string(&mut text)
            .map_err(|_| settings_error())?;
        let InvokeBody::Json(value) = parse(text).map_err(|_| settings_error())? else {
            return Err(settings_error());
        };
        if value["version"].as_u64() != Some(1) {
            return Err(settings_error());
        }
        let folder = |key: &str| -> Result<Option<PathBuf>, String> {
            let entry = &value["bo2rust"][key];
            if entry.is_null() {
                return Ok(None);
            }
            entry
                .as_str()
                .map(|raw| admit::local_path(raw).ok())
                .ok_or_else(settings_error)
        };
        Ok(Self {
            source: folder("source")?,
            game_dir: folder("gameDir")?,
        })
    }

    pub(crate) fn save(&self, path: &Path) -> Result<(), String> {
        let parent = path
            .parent()
            .filter(|parent| parent.is_absolute())
            .ok_or_else(io_error)?;
        fs::create_dir_all(parent).map_err(|_| io_error())?;
        let text = format!(
            r#"{{"version":1,"bo2rust":{{"source":{},"gameDir":{}}}}}"#,
            json_string(self.source.as_deref())?,
            json_string(self.game_dir.as_deref())?
        );
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos());
        let temp = parent.join(format!(".port-folders-{}-{nanos}.tmp", std::process::id()));
        let result = (|| {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)
                .map_err(|_| io_error())?;
            file.write_all(text.as_bytes()).map_err(|_| io_error())?;
            file.sync_all().map_err(|_| io_error())?;
            drop(file);
            // Windows readers may briefly hold the destination open.
            for attempt in 0..5 {
                match fs::rename(&temp, path) {
                    Ok(()) => return Ok(()),
                    Err(error)
                        if cfg!(windows)
                            && error.kind() == std::io::ErrorKind::PermissionDenied
                            && attempt < 4 =>
                    {
                        std::thread::sleep(Duration::from_millis(10))
                    }
                    Err(_) => return Err(io_error()),
                }
            }
            Err(io_error())
        })();
        let _ = fs::remove_file(temp);
        result
    }
}

/// Settings writes are read-modify-write; one at a time.
static SETTINGS_LOCK: Mutex<()> = Mutex::new(());
/// `prepare` and `launch` run one at a time; `port-status` and `stop` stay free.
static PORT_BUSY: AtomicBool = AtomicBool::new(false);

#[derive(Debug)]
pub(crate) struct Busy;
impl Busy {
    pub(crate) fn take() -> Result<Self, String> {
        if PORT_BUSY.swap(true, Ordering::SeqCst) {
            return Err(
                "PORT_BUSY: BO2Rust is still building or starting. Wait for it to finish".into(),
            );
        }
        Ok(Self)
    }
}
impl Drop for Busy {
    fn drop(&mut self) {
        PORT_BUSY.store(false, Ordering::SeqCst);
    }
}
/// A Play, Join, Test, build, import, switch or remove runs in this app (`PORT_BUSY`).
pub(crate) fn busy() -> bool {
    PORT_BUSY.load(Ordering::SeqCst)
}

/// Stops running in this app ([`stop`]); Stop never takes [`Busy`].
static STOPS: AtomicUsize = AtomicUsize::new(0);
struct Stopping;
impl Stopping {
    fn new() -> Self {
        STOPS.fetch_add(1, Ordering::SeqCst);
        Self
    }
}
impl Drop for Stopping {
    fn drop(&mut self) {
        STOPS.fetch_sub(1, Ordering::SeqCst);
    }
}
/// SL1 rule 1: a Play, Join or Stop (or any other [`Busy`] step) is in flight here.
pub(crate) fn action_in_flight() -> bool {
    busy() || STOPS.load(Ordering::SeqCst) > 0
}

/// `release setup`, `approve` and `remove` run one at a time; `release plan` stays free.
static RELEASE_BUSY: AtomicBool = AtomicBool::new(false);

#[derive(Debug)]
pub(crate) struct ReleaseBusy;
impl ReleaseBusy {
    pub(crate) fn take() -> Result<Self, String> {
        if RELEASE_BUSY.swap(true, Ordering::SeqCst) {
            return Err(
                "RELEASE_BUSY: another release step is still running. Wait for it to finish".into(),
            );
        }
        Ok(Self)
    }
}
impl Drop for ReleaseBusy {
    fn drop(&mut self) {
        RELEASE_BUSY.store(false, Ordering::SeqCst);
    }
}

/// The CLI bridge plus where this desktop keeps port folders and where the CLI keeps
/// port assets (`D/ports/<id>/assets`, D = the CLI's data directory).
#[derive(Clone)]
pub(crate) struct Ports {
    pub bridge: CliBridge,
    pub data: PathBuf,
    pub bounds: Bounds,
}

impl Ports {
    pub(crate) fn locate() -> Result<Self, String> {
        let bridge = CliBridge::locate()?;
        // Same rule as the CLI: the debug fixture override, else the local data
        // folder (LOCALAPPDATA; macOS ~/Library/Application Support)/nosblox.
        let data = match &bridge.data {
            Some(data) => data.clone(),
            None => crate::social::local_data_root(&|name| std::env::var_os(name))
                .map_err(|_| "IO: the local app data folder is unavailable".to_string())?
                .join("nosblox"),
        };
        if !data.is_absolute() {
            return Err("PATH_REQUIRED: the data directory must be absolute".into());
        }
        Ok(Self {
            bridge,
            data,
            bounds: Bounds::default(),
        })
    }
    fn settings_path(&self) -> PathBuf {
        self.data.join("desktop").join(SETTINGS_FILE)
    }
    /// These ports serving one window action: its diagnostics op reaches every CLI run
    /// (`NOSBLOX_DIAG_OP`) and every `port.action` record.
    pub(crate) fn with_op(mut self, op: Option<&str>) -> Self {
        self.bridge = self.bridge.with_op(op);
        self
    }
    pub(crate) fn op(&self) -> Option<&str> {
        self.bridge.op.as_deref()
    }

    #[cfg(all(debug_assertions, feature = "live-playtest"))]
    pub(crate) fn playtest_dir(&self) -> PathBuf {
        self.data.join("desktop").join("playtest")
    }

    /// `D/desktop/port-actions.log`: one line per Play, Test, Join and Stop the window
    /// asked for, so a failure the window showed (or a player missed) can be read later.
    pub(crate) fn actions_log(&self) -> PathBuf {
        self.data.join("desktop").join(ACTIONS_LOG)
    }

    /// LX5: one `details-sent` line per invite whose join details went out, and the
    /// window is told so its Sent list reads "Join details sent" at once.
    pub(crate) fn sent(&self, hub: &SocialHub, invites: Vec<String>) {
        for invite in &invites {
            self.record("details-sent", Some(invite), &Ok(String::new()));
        }
        if !invites.is_empty() {
            hub.invites_changed();
        }
    }

    /// Appends `<unix seconds> <action> [invite=<id>] ok|error=<CODE>`. Only the error
    /// code is kept, never the message, so no path, address or secret is written. Best
    /// effort: a failed write never changes the action's result. Past
    /// [`ACTIONS_LOG_LIMIT`] bytes the log moves to `.old` (one generation).
    /// The same line is a `port.action` diagnostics record (`corr` = the invite).
    pub(crate) fn record(
        &self,
        action: &str,
        invite: Option<&str>,
        result: &Result<String, String>,
    ) {
        self.record_timed(action, invite, result, None);
    }
    /// [`Self::record`] with the action's duration for `port.action`.
    pub(crate) fn record_timed(
        &self,
        action: &str,
        invite: Option<&str>,
        result: &Result<String, String>,
        elapsed: Option<Duration>,
    ) {
        crate::diag::port_action(action, invite, self.op(), result, elapsed);
        let outcome = match result {
            Ok(_) => "ok".to_string(),
            Err(error) => {
                let code: String = error_code(error)
                    .chars()
                    .filter(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '_')
                    .take(64)
                    .collect();
                format!("error={}", if code.is_empty() { "OTHER" } else { &code })
            }
        };
        let invite = invite
            .filter(|id| id.len() <= 64 && id.chars().all(|c| c.is_ascii_hexdigit()))
            .map(|id| format!(" invite={id}"))
            .unwrap_or_default();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let path = self.actions_log();
        let _ = (|| -> std::io::Result<()> {
            fs::create_dir_all(path.parent().unwrap_or(&self.data))?;
            if fs::metadata(&path).is_ok_and(|m| m.len() > ACTIONS_LOG_LIMIT) {
                fs::rename(&path, path.with_extension("log.old"))?;
            }
            let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
            writeln!(file, "{now} {action}{invite} {outcome}")
        })();
    }
    fn saved(&self) -> Result<Folders, String> {
        Folders::load(&self.settings_path())
    }

    /// `{"source","gameDir","assetsDir"}`: the saved folders (null when not chosen)
    /// and where nosblox keeps the imported prepared folder (JF1).
    pub(crate) fn folders(&self, package: &str) -> Result<String, String> {
        let package = port_package(package)?;
        let folders = self.saved()?;
        let assets = self.data.join("ports").join(package).join("assets");
        Ok(format!(
            r#"{{"source":{},"gameDir":{},"assetsDir":{}}}"#,
            json_string(folders.source.as_deref())?,
            json_string(folders.game_dir.as_deref())?,
            json_string(Some(&assets))?
        ))
    }

    /// Saves one folder (`source` or `gameDir`) after admitting it.
    pub(crate) fn set_folder(
        &self,
        package: &str,
        kind: &str,
        raw: &str,
    ) -> Result<String, String> {
        port_package(package)?;
        let path = port_folder(raw)?;
        self.save_admitted_folder(package, kind, path)
    }

    fn relink_game_folder(&self, package: &str, raw: &str) -> Result<String, String> {
        port_package(package)?;
        let path = port_folder(raw)?;
        let contract = queries::load(&self.bridge.catalog, package).map_err(core_error)?;
        if !matches!(session::verify_content_folder(&contract, &path), Ok(true)) {
            return Err("RELINK_UNVERIFIED: The required game files were not found in that folder. Your previous folder was not changed.".into());
        }
        self.save_admitted_folder(package, "gameDir", path)
    }

    fn save_admitted_folder(&self, package: &str, kind: &str, path: PathBuf) -> Result<String, String> {
        let _lock = SETTINGS_LOCK.lock().map_err(|_| io_error())?;
        // An unreadable settings file is replaced rather than blocking the fix.
        let mut folders = self.saved().unwrap_or_default();
        match kind {
            "source" => folders.source = Some(path),
            "gameDir" => folders.game_dir = Some(path),
            _ => {
                return Err(
                    "UNKNOWN_FOLDER: choose the BO2Rust folder or the Black Ops 2 folder".into(),
                )
            }
        }
        self.changing(|| folders.save(&self.settings_path()))?;
        self.folders(package)
    }

    /// The saved Black Ops 2 folder while it still exists. A folder that is gone is
    /// left out, so port-status reports the files as not found.
    fn game_dir(&self) -> Result<Option<PathBuf>, String> {
        Ok(self
            .saved()?
            .game_dir
            .filter(|dir| existing_dir(dir).is_ok()))
    }

    /// Read readiness and the host's current view through the core.
    pub(crate) fn status(&self, package: &str) -> Result<String, String> {
        self.status_within(package, self.bounds.status_reuse)
    }

    pub(crate) fn status_within(&self, package: &str, max_age: Duration) -> Result<String, String> {
        let started = Instant::now();
        let game_dir = self.game_dir()?;
        let game_dir_ms = started.elapsed().as_millis() as u64;
        let args = status_args(package, game_dir.as_deref())?;
        if self.fixture_cli_reads() {
            return self.shared_read(args.clone(), max_age, || {
                self.bridge.run_bounded(args, Some(self.bounds.status))
            });
        }
        let package = queries::load(&self.bridge.catalog, package).map_err(core_error)?;
        let mut readiness_ms = None;
        let mut status_json_ms = None;
        let mut source_ms = None;
        let shared_started = Instant::now();
        let (most_recent, source) =
            share::shared().read_with_source(self.read_key(args), max_age, || {
                let source_started = Instant::now();
                let game_dir = match game_dir {
                    Some(path) => Some(path),
                    None => {
                        let roots = self
                            .bridge
                            .steam
                            .as_ref()
                            .map_or_else(detect::default_steam_roots, |root| vec![root.clone()]);
                        detect::content_source(&roots, "black-ops-2").map_err(core_error)?
                    }
                };
                source_ms = Some(source_started.elapsed().as_millis() as u64);
                let readiness_started = Instant::now();
                let status = session::port_readiness(&package, &self.data, game_dir.as_deref())
                    .map_err(core_error)?;
                readiness_ms = Some(readiness_started.elapsed().as_millis() as u64);
                let reports_started = Instant::now();
                let view =
                    queries::status_json(&self.data, &package, &status, &mut std::io::sink())
                        .map_err(core_error);
                status_json_ms = Some(reports_started.elapsed().as_millis() as u64);
                view
            });
        let shared_read_ms = shared_started.elapsed().as_millis() as u64;
        let mut view =
            serde_json::from_str::<serde_json::Value>(&most_recent?).map_err(core_error)?;
        let presence_started = Instant::now();
        let presence = session::session_presence(&package, &self.data);
        let presence_ms = presence_started.elapsed().as_millis() as u64;
        view["session"] =
            serde_json::to_value(presence.map_err(core_error)?).map_err(core_error)?;
        let result = serde_json::to_string(&view).map_err(core_error);
        let elapsed = started.elapsed();
        if elapsed >= Duration::from_millis(100)
            && nosblox_diag::enabled(nosblox_diag::Level::Debug)
        {
            nosblox_diag::record(
                nosblox_diag::Level::Debug,
                "port.status.timing",
                None,
                self.op(),
                nosblox_diag::fields!({
                    "ms": elapsed.as_millis() as u64,
                    "read_source": source.label(),
                    "game_dir_ms": game_dir_ms,
                    "source_ms": source_ms,
                    "shared_read_ms": shared_read_ms,
                    "readiness_ms": readiness_ms,
                    "status_json_ms": status_json_ms,
                    "presence_ms": presence_ms,
                }),
            );
        }
        result
    }

    pub(crate) fn session_facts(&self, package: &str) -> Result<SessionFacts, String> {
        if self.fixture_cli_reads() {
            return status_view(&self.status_within(package, Duration::ZERO)?)
                .map(|(_, facts)| facts);
        }
        let package = queries::load(&self.bridge.catalog, package).map_err(core_error)?;
        session::session_presence(&package, &self.data)
            .map(SessionFacts::from)
            .map_err(core_error)
    }

    fn fixture_cli_reads(&self) -> bool {
        #[cfg(test)]
        {
            !self.bounds.core_reads
        }
        #[cfg(not(test))]
        {
            false
        }
    }

    fn shared_read(
        &self,
        args: Vec<OsString>,
        max_age: Duration,
        read: impl FnOnce() -> Result<String, String>,
    ) -> Result<String, String> {
        share::shared().read(self.read_key(args), max_age, read)
    }

    fn read_key(&self, args: Vec<OsString>) -> Vec<OsString> {
        let mut key = self.read_scope();
        key.extend(args);
        key
    }

    /// The start of every shared read key of this CLI, catalog, Steam and data folder.
    fn read_scope(&self) -> Vec<OsString> {
        vec![
            self.bridge.binary.clone().into(),
            self.bridge.catalog.clone().into(),
            self.bridge.steam.clone().unwrap_or_default().into(),
            self.data.clone().into(),
        ]
    }

    /// Runs one port mutation, then forgets this CLI's shared reads (`ports_share`): the
    /// next `port-status` after Play, Join, Stop, a build or a folder change asks the CLI.
    fn changing<T>(&self, run: impl FnOnce() -> T) -> T {
        let result = run();
        share::shared().invalidate(&self.read_scope());
        result
    }

    /// Build and verify the pinned runtime through the CLI.
    pub(crate) fn prepare(
        &self,
        package: &str,
        _confirmed: bool,
        _approve_native: bool,
        _approved: Option<Vec<Output>>,
    ) -> Result<String, String> {
        port_package(package)?;
        let source = self.saved()?.source.ok_or_else(|| {
            "SOURCE_REQUIRED: choose your BO2Rust folder before building".to_string()
        })?;
        let args = prepare_args(package, &source)?;
        let result = self.changing(|| self.bridge.run_bounded(args, Some(self.bounds.prepare)))?;
        prepare_view(&result)
    }

    pub(crate) fn launch(
        &self,
        package: &str,
        confirmed: bool,
        player_name: Option<&str>,
    ) -> Result<String, String> {
        port_package(package)?;
        let game_dir = self.saved()?.game_dir;
        let args = with_player_name(
            launch_args(package, game_dir.as_deref(), confirmed)?,
            player_name,
        );
        self.changing(|| self.bridge.run_bounded(args, Some(self.bounds.launch)))
    }

    pub(crate) fn stop(&self, package: &str) -> Result<String, String> {
        let args = stop_args(package)?;
        stop_view(&self.changing(|| self.bridge.run_bounded(args, Some(self.bounds.stop)))?)
    }

    /// Copies and verifies a prepared folder the player chose (JF1). The path is
    /// admitted like a saved folder; the Black Ops 2 folder is the saved one.
    pub(crate) fn import(
        &self,
        package: &str,
        raw: &str,
        confirmed: bool,
    ) -> Result<String, String> {
        port_package(package)?;
        if !confirmed {
            return Err("CONFIRMATION_REQUIRED: confirm the import first".into());
        }
        let source = port_folder(raw)?;
        let game_dir = self.saved()?.game_dir;
        let args = import_args(package, &source, game_dir.as_deref(), confirmed)?;
        import_view(&self.changing(|| self.bridge.run_bounded(args, Some(self.bounds.import)))?)
    }

    /// Starts the lobby host on `lan` (JF2); returns `PortHostResult`.
    pub(crate) fn host(
        &self,
        package: &str,
        lan: Ipv4Addr,
        confirmed: bool,
        player_name: Option<&str>,
        playtest: Option<nosblox_core::ports::playtest::Role>,
    ) -> Result<String, String> {
        port_package(package)?;
        let game_dir = self.saved()?.game_dir;
        let args = with_player_name(
            host_args_for(package, lan, game_dir.as_deref(), confirmed, playtest)?,
            player_name,
        );
        host_view(&self.changing(|| self.bridge.run_bounded(args, Some(self.bounds.launch)))?)
    }

    /// Moves the running lobby host's window into the friend's lobby with the request
    /// on stdin (SD13); returns the CLI's JSON. Its errors never hold the join code.
    pub(crate) fn switch_join(&self, request: &JoinRequest) -> Result<String, String> {
        let args = switch_args("join")?;
        self.changing(|| {
            self.bridge
                .run_with_input(args, Some(self.bounds.switch), Some(request.payload()))
        })
        .map_err(|error| scrub(&error, request.code()))
    }

    /// The window back to its own lobby (`home`) or to the menu (`leave`).
    pub(crate) fn switch(&self, op: &str) -> Result<String, String> {
        if op == "join" {
            return Err("UNKNOWN_SWITCH: a join needs the friend's invite".into());
        }
        let args = switch_args(op)?;
        self.changing(|| self.bridge.run_bounded(args, Some(self.bounds.switch)))
    }

    /// Deletes the runtime and the prepared folder (P4.4); saves only with `remove_saves`.
    pub(crate) fn remove(
        &self,
        package: &str,
        confirmed: bool,
        remove_saves: bool,
    ) -> Result<String, String> {
        let args = remove_args(package, confirmed, remove_saves)?;
        remove_view(&self.changing(|| self.bridge.run_bounded(args, Some(self.bounds.remove)))?)
    }

    /// `release plan`: everything the release consent screen shows.
    pub(crate) fn release_plan(&self, package: &str) -> Result<String, String> {
        release_plan_view(
            &self
                .bridge
                .run_bounded(release_plan_args(package)?, Some(self.bounds.status))?,
        )
    }

    /// `release setup`. The CLI binds no digest here, so the files a fresh unpack
    /// deletes are compared first: the player agreed to delete exactly `replaces`.
    pub(crate) fn release_setup(
        &self,
        package: &str,
        confirmed: bool,
        approve_download: bool,
        replaces: Vec<String>,
    ) -> Result<String, String> {
        let args = release_setup_args(package, confirmed, approve_download)?;
        let mut seen = replaces;
        seen.sort();
        let plan = self
            .bridge
            .run_bounded(release_plan_args(package)?, Some(self.bounds.status))?;
        if setup_replaces(&plan)? != seen {
            return Err(plan_changed());
        }
        release_setup_view(
            &self.changing(|| self.bridge.run_bounded(args, Some(self.bounds.release)))?,
        )
    }

    /// `release approve --expect-plan <digest>`: exactly the plan the player saw.
    pub(crate) fn release_approve(
        &self,
        package: &str,
        expect_plan: &str,
        confirmed: bool,
    ) -> Result<String, String> {
        let args = release_approve_args(package, expect_plan, confirmed)?;
        release_approve_view(
            &self.changing(|| self.bridge.run_bounded(args, Some(self.bounds.release)))?,
        )
    }

    /// `release remove`: nosblox's own release folder only.
    pub(crate) fn release_remove(&self, package: &str, confirmed: bool) -> Result<String, String> {
        let args = release_remove_args(package, confirmed)?;
        release_remove_view(
            &self.changing(|| self.bridge.run_bounded(args, Some(self.bounds.release)))?,
        )
    }

    /// The SD15 exchange operates on the current host's control directory.
    pub(crate) fn ingame(&self, request: &[u8]) -> Result<String, String> {
        if self.fixture_cli_reads() {
            return self.bridge.run_with_input(
                ingame_args(),
                Some(self.bounds.status),
                Some(request),
            );
        }
        let package = queries::load(&self.bridge.catalog, PORT_PACKAGE).map_err(core_error)?;
        let report =
            queries::exchange_invites(&package, &self.data, request).map_err(core_error)?;
        serde_json::to_string(&report).map_err(core_error)
    }

    /// Read the manifest used for the local-dev port check.
    pub(crate) fn manifest(&self, package: &str) -> Result<String, String> {
        let args = catalog_args(package)?;
        self.shared_read(args.clone(), self.bounds.manifest_reuse, || {
            if self.fixture_cli_reads() {
                return self.bridge.run_bounded(args, Some(self.bounds.status));
            }
            let package = queries::load(&self.bridge.catalog, package).map_err(core_error)?;
            serde_json::to_string(&package).map_err(core_error)
        })
    }

    /// The running lobby host's `port-lobby` join, or None while none runs or while
    /// its window plays in a friend's lobby (`LOBBY_AWAY`: join details for this
    /// lobby wait until the window is back; sent invites stay valid). Errors keep
    /// only the CLI's error code.
    pub(crate) fn lobby(&self) -> Result<Option<Join>, String> {
        let result = if self.fixture_cli_reads() {
            self.bridge
                .run_bounded(invite_args(PORT_PACKAGE)?, Some(self.bounds.status))
        } else {
            let package = queries::load(&self.bridge.catalog, PORT_PACKAGE).map_err(core_error)?;
            session::port_invite(&package, &self.data)
                .map_err(core_error)
                .and_then(|invite| serde_json::to_string(&invite).map_err(core_error))
        };
        match result {
            Ok(output) => lobby_join(&output).map(Some),
            Err(error) if ["SESSION_NOT_RUNNING", "LOBBY_AWAY"].contains(&error_code(&error)) => {
                Ok(None)
            }
            Err(error) => Err(format!(
                "{}: the running lobby's join details could not be read",
                error_code(&error)
            )),
        }
    }

    /// This PC's BO2Rust facts for the port check, or None when it is not ready.
    pub(crate) fn install(&self) -> Result<Option<PortInstall>, String> {
        let status = self.status(PORT_PACKAGE)?;
        if port_install(&status, "")?.is_none() {
            return Ok(None);
        }
        let manifest = self.manifest(PORT_PACKAGE)?;
        let version = crate::signal::catalog_package(PORT_PACKAGE, &manifest)?.version;
        port_install(&status, &version)
    }
}

/// What this desktop remembers about the port sessions it started. Nothing secret:
/// session and invite ids only. The second field mirrors `running == Some(true)` for
/// [`PortRuntime::seen_running_now`], which must never wait for the lock.
#[derive(Default)]
pub(crate) struct PortRuntime(Mutex<RuntimeState>, AtomicBool);
#[derive(Default)]
struct RuntimeState {
    /// `session.running` at the last look, so a change refreshes presence once.
    running: Option<bool>,
    /// A [`watch`] task runs.
    watching: bool,
    /// The in-game invite bridge runs (SD15, [`crate::ingame::bridge`]).
    ingame: bool,
    /// The session facts of the last look, for SL4's change event.
    last: Option<SessionFacts>,
    observed_at: Option<Instant>,
    /// Called once per look whose facts changed ([`SessionFacts::shape`]): the app
    /// emits [`SESSION_CHANGED`]; tests count.
    on_change: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Lobby openings in flight ([`Opening`]), and a count bumped at each one's start
    /// and end.
    opening: usize,
    epoch: u64,
    /// SL2 rule 7: a revoke of sent join details was left unsent, and whether its
    /// background retry runs now.
    revoke: Arc<RevokeRetry>,
}

/// SL2 rule 7's retry state, shared with the background retry.
#[derive(Default)]
struct RevokeRetry {
    pending: AtomicBool,
    running: AtomicBool,
}

/// The claim on the one background revoke retry ([`PortRuntime::claim_revoke_retry`]).
pub(crate) struct RevokeClaim(Arc<RevokeRetry>);
impl RevokeClaim {
    /// Records the retry's outcome (`left`: still unsent) and frees the claim.
    pub(crate) fn done(self, left: usize) {
        self.0.pending.store(left > 0, Ordering::SeqCst);
    }
}
impl Drop for RevokeClaim {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::SeqCst);
    }
}

/// SL4 rule 2: the window's event when a look found that the session started or
/// ended, its window moved (own lobby, a friend's address, the menu), or its lobby
/// opened or closed. It carries nothing; pages re-read port-status.
pub(crate) const SESSION_CHANGED: &str = "ports://session-changed";

impl PortRuntime {
    /// Where [`look`] reports a change of the session's facts (SL4).
    pub(crate) fn set_on_change(&self, notify: impl Fn() + Send + Sync + 'static) {
        self.with(|state| state.on_change = Some(Arc::new(notify)));
    }
    /// Commit one observation in read order so a late page read cannot undo a
    /// newer watcher result or a lobby opened while the read was in flight.
    fn observe_facts(
        &self,
        facts: &SessionFacts,
        seen: crate::diag::PortSeen,
        started: Instant,
        epoch: Option<u64>,
    ) -> Option<(bool, bool, bool)> {
        self.with(|state| {
            if epoch != Some(state.epoch)
                || state.opening != 0
                || state.observed_at.is_some_and(|previous| started < previous)
            {
                return None;
            }
            let first = state.running.is_none();
            let changed = state
                .running
                .map_or(facts.running, |before| before != facts.running);
            let notify = state.last.as_ref().is_some_and(|last| last != facts);
            state.running = Some(facts.running);
            self.1.store(facts.running, Ordering::SeqCst);
            state.observed_at = Some(started);
            state.last = Some(facts.clone());
            crate::diag::port_seen(seen);
            Some((changed, first, notify))
        })
    }
    /// Records how many revokes a revoke pass left unsent (SL2 rule 7).
    pub(crate) fn revoke_left(&self, left: usize) {
        self.with(|state| state.revoke.pending.store(left > 0, Ordering::SeqCst));
    }
    /// Whether a revoke is still left unsent (tests read it).
    #[cfg(test)]
    pub(crate) fn revoke_pending(&self) -> bool {
        self.with(|state| state.revoke.pending.load(Ordering::SeqCst))
    }
    /// Whether a background revoke retry runs now (tests wait for it).
    #[cfg(test)]
    pub(crate) fn revoke_retrying(&self) -> bool {
        self.with(|state| state.revoke.running.load(Ordering::SeqCst))
    }
    /// The claim on a background revoke retry: only while one is left unsent and no
    /// retry runs.
    fn claim_revoke_retry(&self) -> Option<RevokeClaim> {
        let retry = self.with(|state| state.revoke.clone());
        (retry.pending.load(Ordering::SeqCst) && !retry.running.swap(true, Ordering::SeqCst))
            .then(|| RevokeClaim(retry))
    }
    /// None while this app opens a lobby; else a value that changes whenever an
    /// opening starts or ends.
    fn lobby_epoch(&self) -> Option<u64> {
        self.with(|state| (state.opening == 0).then_some(state.epoch))
    }
    fn notify_change(&self) {
        if let Some(notify) = self.with(|state| state.on_change.clone()) {
            notify();
        }
    }
    fn with<T>(&self, task: impl FnOnce(&mut RuntimeState) -> T) -> T {
        task(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
    pub(crate) fn set_running(&self, running: bool) {
        self.with(|state| {
            state.running = Some(running);
            self.1.store(running, Ordering::SeqCst);
        });
    }
    /// SL1, the Dock's Quit (terminate.rs): whether the last look saw a running session,
    /// from memory only, never waiting and never reading the CLI. No look yet answers
    /// false. While another thread holds the lock, the mirror of the last value set
    /// answers (the lock is held only for short in-memory steps).
    // Only macOS has the veto that asks; elsewhere just the tests call this.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn seen_running_now(&self) -> bool {
        match self.0.try_lock() {
            Ok(state) => state.running == Some(true),
            Err(std::sync::TryLockError::Poisoned(poisoned)) => {
                poisoned.into_inner().running == Some(true)
            }
            Err(std::sync::TryLockError::WouldBlock) => self.1.load(Ordering::SeqCst),
        }
    }
    /// True for the one caller that should start a [`watch`] task.
    pub(crate) fn start_watch(&self) -> bool {
        self.with(|state| !std::mem::replace(&mut state.watching, true))
    }
    /// True for the one caller that should start the in-game invite bridge (SD15).
    pub(crate) fn start_ingame(&self) -> bool {
        self.with(|state| !std::mem::replace(&mut state.ingame, true))
    }
    /// The bridge ended; the next session's watcher starts a new one.
    pub(crate) fn ingame_ended(&self) {
        self.with(|state| state.ingame = false);
    }
    /// Whether the last look saw no running session (the bridge then ends). No look
    /// yet is not an end.
    pub(crate) fn seen_ended(&self) -> bool {
        self.with(|state| state.running == Some(false))
    }
    /// Whether a [`watch`] task should look again: only while the last look saw a
    /// running session. Otherwise (or when `give_up`) the task ends here, under the
    /// same lock that a new session's [`Self::start_watch`] takes.
    fn keep_watching(&self, give_up: bool) -> bool {
        self.with(|state| {
            let keep = !give_up && state.running == Some(true);
            state.watching = keep;
            keep
        })
    }
    /// Records `running`; true when it changed since the last look, or on the first
    /// look at a running session.
    #[cfg(test)]
    pub(crate) fn running_changed(&self, running: bool) -> bool {
        self.observe(running).0
    }
    /// [`Self::running_changed`], plus whether this was the first look of all (this
    /// app just started, or restarted after its lobby ended without it).
    #[cfg(test)]
    fn observe(&self, running: bool) -> (bool, bool) {
        self.with(|state| {
            let first = state.running.is_none();
            let changed = state.running.map_or(running, |before| before != running);
            state.running = Some(running);
            self.1.store(running, Ordering::SeqCst);
            (changed, first)
        })
    }
}

/// Runs off the async runtime, so a long CLI step never blocks other commands.
pub(crate) async fn off_runtime<T: Send + 'static>(
    task: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|e| format!("CLI_TASK: {e}"))?
}

/// Runs off the async runtime, so a long build never blocks other commands.
async fn blocking(
    task: impl FnOnce() -> Result<String, String> + Send + 'static,
) -> Result<Response, String> {
    off_runtime(task).await.map(Response::new)
}

/// `port_assets_import` (JF1).
pub(crate) async fn import(
    ports: Ports,
    package: String,
    path: String,
    confirmed: bool,
) -> Result<String, String> {
    off_runtime(move || ports.import(&package, &path, confirmed)).await
}

/// `port_host` (P4.6, SD5, SD10): the RFC1918 address, the CLI lobby host, then join
/// details for accepted BO2Rust invites and presence. Signaling problems never undo
/// the running lobby; the invite list shows them.
pub(crate) async fn host(
    hub: &Arc<SocialHub>,
    runtime: &PortRuntime,
    ports: Ports,
    package: String,
    confirmed: bool,
    candidates: Vec<Candidate>,
) -> Result<String, String> {
    open_lobby(hub, runtime, ports, package, confirmed, candidates, "play").await
}

/// Play's steps, logged as `action` (`play`, or `join-opens-lobby` for a Join that
/// found no game running).
async fn open_lobby(
    hub: &Arc<SocialHub>,
    runtime: &PortRuntime,
    ports: Ports,
    package: String,
    _confirmed: bool,
    candidates: Vec<Candidate>,
    action: &str,
) -> Result<String, String> {
    port_package(&package)?;
    let lan = lan_address(&candidates)?;
    open_lobby_at(hub, runtime, ports, package, lan, action, None).await
}

pub(crate) async fn open_lobby_at(
    hub: &Arc<SocialHub>,
    runtime: &PortRuntime,
    ports: Ports,
    package: String,
    lan: Ipv4Addr,
    action: &str,
    playtest: Option<nosblox_core::ports::playtest::Role>,
) -> Result<String, String> {
    let _opening = Opening::new(runtime);
    let log = ports.clone();
    let started = std::time::Instant::now();
    // SD12 (2026-11-30): the window's in-game name is the player's nosblox name.
    let name = own_player_name(hub).await;
    let result =
        off_runtime(move || ports.host(&package, lan, true, name.as_deref(), playtest)).await;
    log.record_timed(action, None, &result, Some(started.elapsed()));
    let result = result?;
    runtime.set_running(true);
    // Lobbies (2026-11-30): join details still marked sent belong to an earlier lobby
    // that ended without Stop (no lobby ran before this Play). Revoke them before the
    // new lobby's details go out, so friends never keep a lobby that is gone.
    let revoked = hub.revoke_port_sessions().await;
    runtime.revoke_left(revoked.left);
    log.sent(hub, hub.send_port_sessions().await);
    let _ = hub.refresh_presence_now().await;
    Ok(result)
}

/// [`join_from`] from the app's button.
#[cfg(test)]
pub(crate) async fn join(
    hub: &Arc<SocialHub>,
    runtime: &PortRuntime,
    ports: Ports,
    invite_id: String,
    confirmed: bool,
    candidates: Vec<Candidate>,
) -> Result<String, String> {
    join_from(
        hub,
        runtime,
        ports,
        invite_id,
        confirmed,
        candidates,
        JoinFrom::App,
    )
    .await
}

/// Who pressed Join: the app's button, or the game window of one session (SD15).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum JoinFrom {
    /// With nothing running, the Join opens this PC's lobby first (SD13).
    App,
    /// Moves the window of this session only; never opens a lobby: a session that
    /// ended or was replaced meanwhile refuses with `GAME_ENDED`.
    Game(String),
}

/// The invites whose Join runs now (app or game), so an in-game Join on the invite the
/// app is joining waits for it rather than failing with BUSY (SD15).
static JOINING: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Marks one invite as being joined while it lives.
pub(crate) struct Joining(String);
impl Joining {
    pub(crate) fn new(invite_id: &str) -> Self {
        JOINING
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(invite_id.to_owned());
        Self(invite_id.to_owned())
    }
}
impl Drop for Joining {
    fn drop(&mut self) {
        let mut joining = JOINING.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = joining.iter().position(|id| *id == self.0) {
            joining.remove(at);
        }
    }
}

/// Whether a Join of `invite_id` runs now.
pub(crate) fn joining(invite_id: &str) -> bool {
    JOINING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .any(|id| id == invite_id)
}

/// `port_join` (P4.6, SD13 as amended 2026-11-30): only a current, joinable BO2Rust
/// lobby invite whose port check passes; every refusal comes before any CLI call. The
/// request is built from the stored descriptor and reaches the CLI on stdin only.
///
/// Every game this desktop starts is a lobby host, and its one window can change
/// lobbies (`bo2rust-client-control/v1`). So a Join moves the running window into the
/// friend's lobby (`port-switch --join`): nothing stops, this PC's own lobby keeps
/// running and its sent invites stay valid (their join details wait while the window
/// is away). With no game running, Join first opens this PC's own lobby as Play does.
/// A Test window (two windows, developer mode) cannot change lobbies; the CLI refuses
/// it (`SWITCH_UNSUPPORTED`) and it keeps running.
pub(crate) async fn join_from(
    hub: &Arc<SocialHub>,
    runtime: &PortRuntime,
    ports: Ports,
    invite_id: String,
    confirmed: bool,
    candidates: Vec<Candidate>,
    from: JoinFrom,
) -> Result<String, String> {
    if !confirmed {
        return Err("CONFIRMATION_REQUIRED: confirm the join first".into());
    }
    let started = std::time::Instant::now();
    let request = hub.port_join_request(&invite_id).await;
    // The join path's first step: the invite's join details and this PC's port check.
    crate::diag::port_action(
        "join-request",
        Some(&invite_id),
        ports.op(),
        &request
            .as_ref()
            .map(|_| String::new())
            .map_err(Clone::clone),
        Some(started.elapsed()),
    );
    let request = Arc::new(request?);
    let looked = ports.clone();
    let status = off_runtime(move || looked.status(PORT_PACKAGE)).await?;
    let before = status_view(&status)?.1;
    if let JoinFrom::Game(session) = &from {
        if !before.running || before.id.as_deref() != Some(session.as_str()) {
            return Err("GAME_ENDED: The game this Join was pressed in has ended".into());
        }
    }
    if !before.running {
        open_lobby(
            hub,
            runtime,
            ports.clone(),
            PORT_PACKAGE.into(),
            true,
            candidates,
            "join-opens-lobby",
        )
        .await?;
    }
    let pids_before = game_pids(&ports).await;
    let switching = ports.clone();
    let switch_started = std::time::Instant::now();
    let result = off_runtime(move || switching.switch_join(&request)).await;
    ports.record_timed(
        "switch-join",
        Some(&invite_id),
        &result,
        Some(switch_started.elapsed()),
    );
    let output = result?;
    // The CLI scanned this PC's session folder for the friend's code before deleting
    // its file; anything but `clean` is kept, by code only (never a file name).
    let clean =
        matches!(parse(output.clone()), Ok(InvokeBody::Json(cli)) if cli["codeScan"] == "clean");
    if !clean {
        ports.record(
            "switch-code-scan",
            Some(&invite_id),
            &Err("CODE_FOUND: not clean".into()),
        );
    }
    let view = switch_view(&output, Some(&invite_id))?;
    // A running window moves (SD13): same session, same game processes.
    if before.running {
        let pids_after = game_pids(&ports).await;
        crate::diag::check_switch(
            "join",
            Some(&invite_id),
            ports.op(),
            (before.id.as_deref(), &pids_before),
            (switched_session(&view).as_deref(), &pids_after),
        );
    }
    // The CLI returns once the friend's lobby admitted the window.
    match hub.invite_mark_joined(invite_id.clone()).await {
        Ok(_) => {}
        // Revoked, expired or gone meanwhile: nothing to mark.
        Err(error) if error_code(&error) == "SIGNAL_FLOW" => {}
        Err(error) => ports.record("mark-joined", Some(&invite_id), &Err(error)),
    }
    runtime.set_running(true);
    let _ = hub.refresh_presence_now().await;
    Ok(view)
}

/// `port_switch` (SD13): the running window back to this PC's own lobby (`home`), or
/// to the menu (`leave`), without restarting anything. Back home, join details for
/// friends who accepted meanwhile go out at once.
pub(crate) async fn switch(
    hub: &Arc<SocialHub>,
    ports: Ports,
    package: String,
    op: String,
) -> Result<String, String> {
    port_package(&package)?;
    if !["home", "leave"].contains(&op.as_str()) {
        return Err("UNKNOWN_SWITCH: choose home or leave".into());
    }
    let log = ports.clone();
    let asked = op.clone();
    let pids_before = game_pids(&log).await;
    let session_before = crate::diag::last_port()
        .filter(|seen| seen.running)
        .and_then(|seen| seen.session);
    let started = std::time::Instant::now();
    let result = off_runtime(move || ports.switch(&asked)).await;
    log.record_timed(
        &format!("switch-{op}"),
        None,
        &result,
        Some(started.elapsed()),
    );
    let view = switch_view(&result?, None)?;
    let pids_after = game_pids(&log).await;
    crate::diag::check_switch(
        &op,
        None,
        log.op(),
        (session_before.as_deref(), &pids_before),
        (switched_session(&view).as_deref(), &pids_after),
    );
    if op == "home" {
        log.sent(hub, hub.send_port_sessions().await);
    }
    Ok(view)
}

/// The game processes for a switch's diagnostics check: off the async runtime, empty
/// when diagnostics are off or the listing fails. Never fails the switch.
async fn game_pids(ports: &Ports) -> Vec<u32> {
    // Fake CLI sessions own no native game processes. Keep their session-ID
    // check independent of real BO2Rust windows or probes on the test machine.
    if ports.fixture_cli_reads() {
        return vec![];
    }
    off_runtime(|| Ok(crate::diag::game_pids()))
        .await
        .unwrap_or_default()
}

/// `port_stop` (P4.6): as slice 1, then the host's session-sent BO2Rust invites are
/// revoked (SD10) and presence returns to Online. A session that already ended
/// (`SESSION_NOT_RUNNING`) revokes them too: that lobby is gone.
pub(crate) async fn stop(
    hub: &Arc<SocialHub>,
    runtime: &PortRuntime,
    ports: Ports,
    package: String,
) -> Result<String, String> {
    port_package(&package)?;
    let _stopping = Stopping::new();
    let log = ports.clone();
    let started = std::time::Instant::now();
    let result = off_runtime(move || ports.stop(&package)).await;
    log.record_timed("stop", None, &result, Some(started.elapsed()));
    let ended = match &result {
        Ok(_) => true,
        Err(error) => error_code(error) == "SESSION_NOT_RUNNING",
    };
    if ended {
        runtime.set_running(false);
        let revoked = hub.revoke_port_sessions().await;
        runtime.revoke_left(revoked.left);
        let _ = hub.refresh_presence_now().await;
    }
    result
}

/// `port_status` (P4.6): the desktop's `PortStatus`; a change of `session.running`
/// refreshes presence, and the tracked joiner's admission marks its invite joined.
/// A session that ended by itself (its window closed, the host stopped) revokes the
/// sent BO2Rust invites as Stop does: that lobby is gone (JF7).
/// The `port_status` command uses [`look`], which also returns the facts.
#[cfg(test)]
pub(crate) async fn status(
    hub: &Arc<SocialHub>,
    runtime: &PortRuntime,
    ports: Ports,
    package: String,
) -> Result<String, String> {
    look(hub, runtime, ports, package)
        .await
        .map(|(view, _)| view)
}

#[tauri::command]
pub(crate) async fn port_status(
    app: tauri::AppHandle,
    hub: tauri::State<'_, Arc<SocialHub>>,
    runtime: tauri::State<'_, PortRuntime>,
    package: String,
) -> Result<Response, String> {
    let (view, facts, watch) =
        look_and_follow(hub.inner(), runtime.inner(), Ports::locate()?, package).await?;
    // LX5: an app started over a running session (a restart) watches it too, so a
    // friend's accept still gets join details within seconds.
    if watch {
        run_watch(&app);
    }
    if claim_ingame(runtime.inner(), &facts) {
        crate::ingame::run(&app);
    }
    Ok(Response::new(view))
}
#[tauri::command]
pub(crate) async fn port_folders_get(package: String) -> Result<Response, String> {
    blocking(move || Ports::locate()?.folders(&package)).await
}

#[tauri::command]
pub(crate) async fn port_verify_built_runtime(package: String, revision: String) -> Result<usize, String> {
    off_runtime(move || {
        let package = port_package(&package)?;
        let ports = Ports::locate()?;
        let selected = queries::load(&ports.bridge.catalog, package).map_err(core_error)?;
        if !selected.port.as_ref().is_some_and(|port| port.runtime.rev == revision) {
            return Err("RUNTIME_CHANGED".into());
        }
        session::verify_built_runtime(&selected, &ports.data).map_err(core_error)
    })
    .await
    .map_err(|_| "RUNTIME_UNVERIFIED: The built runtime files could not be verified against their recorded hashes.".into())
}
/// The prompt of the folder picker for one saved folder kind (fixed text only).
pub(crate) fn pick_prompt(kind: &str) -> Result<&'static str, String> {
    match kind {
        "gameDir" => Ok("Choose your Black Ops II folder"),
        "source" => Ok("Choose your BO2Rust folder"),
        _ => Err("UNKNOWN_FOLDER: choose the BO2Rust folder or the Black Ops 2 folder".into()),
    }
}

/// `{"path":string|null}` from what the picker printed: null when the player cancelled.
pub(crate) fn picked_json(printed: Option<&str>) -> Result<String, String> {
    let path = printed
        .map(|text| text.trim_end_matches(['\n', '\r']))
        .filter(|text| !text.is_empty())
        .map(|text| {
            PathBuf::from(
                text.strip_suffix('/')
                    .filter(|t| !t.is_empty())
                    .unwrap_or(text),
            )
        });
    Ok(format!(r#"{{"path":{}}}"#, json_string(path.as_deref())?))
}

/// macOS: the system "choose folder" dialog through `/usr/bin/osascript`. The script
/// is fixed; the prompt is one of `pick_prompt`'s fixed texts, passed as an argument.
/// No shell, empty environment, no input. Cancel (`-128`) is not an error.
#[cfg(target_os = "macos")]
fn pick_folder(prompt: &str) -> Result<String, String> {
    use std::process::{Command, Stdio};
    const SCRIPT: &str = "on run argv\n\
        tell me to activate\n\
        try\n\
        return POSIX path of (choose folder with prompt (item 1 of argv))\n\
        on error number -128\n\
        return \"\"\n\
        end try\n\
        end run";
    let output = Command::new("/usr/bin/osascript")
        .env_clear()
        .args(["-e", SCRIPT, prompt])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| {
            format!("PICKER_FAILED: the folder picker did not open ({e}). Type the folder instead")
        })?;
    if !output.status.success() {
        return Err(
            "PICKER_FAILED: the folder picker did not open. Type the folder instead".into(),
        );
    }
    let text = String::from_utf8(output.stdout).map_err(|_| {
        "PICKER_FAILED: the folder name is not readable. Type the folder instead".to_string()
    })?;
    picked_json(Some(&text))
}

/// Windows: the system folder dialog through `tauri-plugin-dialog` (Emma approved the
/// download, 2026-11-28; ADR 0017). Only this Rust call uses it: no dialog permission is
/// granted to the page. Cancel is not an error.
#[cfg(windows)]
fn pick_folder_windows(app: &tauri::AppHandle, prompt: &str) -> Result<String, String> {
    use tauri_plugin_dialog::DialogExt;
    match app.dialog().file().set_title(prompt).blocking_pick_folder() {
        None => picked_json(None),
        Some(picked) => {
            let path = picked.into_path().map_err(|_| {
                "PICKER_FAILED: the folder name is not readable. Type the folder instead"
                    .to_string()
            })?;
            picked_json(Some(&path.to_string_lossy()))
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn pick_folder(_prompt: &str) -> Result<String, String> {
    Err("PICKER_UNAVAILABLE: type the folder instead".into())
}

/// Opens the system folder picker (macOS and Windows) and returns the chosen folder
/// without saving it; `port_folder_set` admits and saves it. Other platforms keep the
/// typed field.
#[tauri::command]
pub(crate) async fn port_folder_pick(
    app: tauri::AppHandle,
    package: String,
    kind: String,
) -> Result<Response, String> {
    blocking(move || {
        port_package(&package)?;
        let prompt = pick_prompt(&kind)?;
        #[cfg(windows)]
        return pick_folder_windows(&app, prompt);
        #[cfg(not(windows))]
        {
            let _ = &app;
            pick_folder(prompt)
        }
    })
    .await
}
/// A setup step as one `port.action` record (`setup-…`), with the window's op.
fn setup_step(
    action: &str,
    op: Option<&str>,
    step: impl FnOnce(Ports) -> Result<String, String>,
) -> Result<String, String> {
    let started = std::time::Instant::now();
    let ports = Ports::locate().map(|ports| ports.with_op(op));
    let result = ports.and_then(step);
    crate::diag::port_action(action, None, op, &result, Some(started.elapsed()));
    result
}
#[tauri::command]
pub(crate) async fn port_folder_set(
    package: String,
    kind: String,
    path: String,
    diag_op: Option<String>,
    verify_relink: Option<bool>,
) -> Result<Response, String> {
    blocking(move || {
        setup_step(
            &format!(
                "setup-folder-{}",
                if kind == "source" { "source" } else { "game" }
            ),
            diag_op.as_deref(),
            |ports| match (verify_relink, kind.as_str()) {
                (Some(true), "gameDir") => ports.relink_game_folder(&package, &path),
                (Some(true), _) => Err("UNKNOWN_FOLDER: Only the game folder can be relinked".into()),
                _ => ports.set_folder(&package, &kind, &path),
            },
        )
    })
    .await
}
#[tauri::command]
pub(crate) async fn port_prepare(
    package: String,
    confirmed: bool,
    approve_native: bool,
    approved: Option<Vec<Output>>,
    diag_op: Option<String>,
) -> Result<Response, String> {
    blocking(move || {
        let _busy = Busy::take()?;
        setup_step("setup-build", diag_op.as_deref(), |ports| {
            ports.prepare(&package, confirmed, approve_native, approved)
        })
    })
    .await
}
#[tauri::command]
pub(crate) async fn port_launch(
    app: tauri::AppHandle,
    hub: tauri::State<'_, Arc<SocialHub>>,
    runtime: tauri::State<'_, PortRuntime>,
    package: String,
    confirmed: bool,
    diag_op: Option<String>,
) -> Result<Response, String> {
    let name = own_player_name(&hub).await;
    let result = off_runtime(move || {
        let _busy = Busy::take()?;
        let ports = Ports::locate()?.with_op(diag_op.as_deref());
        let started = std::time::Instant::now();
        let result = ports.launch(&package, confirmed, name.as_deref());
        ports.record_timed("test", None, &result, Some(started.elapsed()));
        result
    })
    .await?;
    // Play is a running session too: "Playing BO2Rust" (S5.3).
    runtime.set_running(true);
    let _ = hub.refresh_presence_now().await;
    spawn_watch(&app);
    Ok(Response::new(result))
}
#[tauri::command]
pub(crate) async fn port_stop(
    hub: tauri::State<'_, Arc<SocialHub>>,
    runtime: tauri::State<'_, PortRuntime>,
    package: String,
    diag_op: Option<String>,
) -> Result<Response, String> {
    let ports = located("stop", diag_op.as_deref())?;
    crate::diag::scoped(
        diag_op.as_deref(),
        stop(hub.inner(), runtime.inner(), ports, package),
    )
    .await
    .map(Response::new)
}
/// `Ports::locate` for a window action; a failure is that action's `port.action`.
fn located(action: &str, op: Option<&str>) -> Result<Ports, String> {
    let ports = Ports::locate();
    if let Err(error) = &ports {
        crate::diag::port_action(action, None, op, &Err(error.clone()), None);
    }
    Ok(ports?.with_op(op))
}
#[tauri::command]
pub(crate) async fn port_assets_import(
    package: String,
    path: String,
    confirmed: bool,
    diag_op: Option<String>,
) -> Result<Response, String> {
    let _busy = Busy::take()?;
    let ports = located("setup-import", diag_op.as_deref())?;
    let started = std::time::Instant::now();
    let result = import(ports, package, path, confirmed).await;
    crate::diag::port_action(
        "setup-import",
        None,
        diag_op.as_deref(),
        &result,
        Some(started.elapsed()),
    );
    result.map(Response::new)
}
#[tauri::command]
pub(crate) async fn port_host(
    app: tauri::AppHandle,
    hub: tauri::State<'_, Arc<SocialHub>>,
    runtime: tauri::State<'_, PortRuntime>,
    package: String,
    confirmed: bool,
    diag_op: Option<String>,
) -> Result<Response, String> {
    let _busy = Busy::take()?;
    let ports = located("play", diag_op.as_deref())?;
    // A routing lookup only: UDP connect selects a route and sends no packets.
    let candidates = off_runtime(|| Ok(nosblox_connect::lan_candidates(1))).await?;
    let result = crate::diag::scoped(
        diag_op.as_deref(),
        host(
            hub.inner(),
            runtime.inner(),
            ports,
            package,
            confirmed,
            candidates,
        ),
    )
    .await?;
    spawn_watch(&app);
    crate::ingame::ensure(&app);
    Ok(Response::new(result))
}
#[tauri::command]
pub(crate) async fn port_join(
    app: tauri::AppHandle,
    hub: tauri::State<'_, Arc<SocialHub>>,
    runtime: tauri::State<'_, PortRuntime>,
    invite_id: String,
    confirmed: bool,
    diag_op: Option<String>,
) -> Result<Response, String> {
    let _busy = Busy::take()?;
    let ports = located("join", diag_op.as_deref())?;
    let result = join_action(
        hub.inner(),
        runtime.inner(),
        ports,
        invite_id,
        confirmed,
        JoinFrom::App,
    )
    .await?;
    spawn_watch(&app);
    crate::ingame::ensure(&app);
    Ok(Response::new(result))
}

/// The Join of `port_join` once [`Busy`] is held, shared with the in-game Join (SD15):
/// the routing lookup, [`join`] under the action's op, and one `port.action` record.
pub(crate) async fn join_action(
    hub: &Arc<SocialHub>,
    runtime: &PortRuntime,
    ports: Ports,
    invite_id: String,
    confirmed: bool,
    from: JoinFrom,
) -> Result<String, String> {
    // Used only when no game runs yet: a routing lookup, no packets (as port_host).
    let candidates = off_runtime(|| Ok(nosblox_connect::lan_candidates(1))).await?;
    let started = std::time::Instant::now();
    let op = ports.op().map(str::to_owned);
    let corr = invite_id.clone();
    let _joining = Joining::new(&invite_id);
    let result = crate::diag::scoped(
        op.as_deref(),
        join_from(hub, runtime, ports, invite_id, confirmed, candidates, from),
    )
    .await;
    // The whole Join as the window saw it; its steps are their own records.
    crate::diag::port_action(
        "join",
        Some(&corr),
        op.as_deref(),
        &result,
        Some(started.elapsed()),
    );
    result
}
#[tauri::command]
pub(crate) async fn port_switch(
    hub: tauri::State<'_, Arc<SocialHub>>,
    package: String,
    op: String,
    diag_op: Option<String>,
) -> Result<Response, String> {
    let _busy = Busy::take()?;
    let ports = located(&format!("switch-{op}"), diag_op.as_deref())?;
    crate::diag::scoped(diag_op.as_deref(), switch(hub.inner(), ports, package, op))
        .await
        .map(Response::new)
}

/// `port_remove` (P4.4): runs one at a time with build, import and Play; the CLI
/// refuses while a session runs.
#[tauri::command]
pub(crate) async fn port_remove(
    package: String,
    confirmed: bool,
    remove_saves: bool,
    diag_op: Option<String>,
) -> Result<Response, String> {
    blocking(move || {
        let _busy = Busy::take()?;
        setup_step("remove", diag_op.as_deref(), |ports| {
            ports.remove(&package, confirmed, remove_saves)
        })
    })
    .await
}
#[tauri::command]
pub(crate) async fn release_plan(package: String) -> Result<Response, String> {
    blocking(move || Ports::locate()?.release_plan(&package)).await
}
#[tauri::command]
pub(crate) async fn release_setup(
    package: String,
    confirmed: bool,
    approve_download: bool,
    replaces: Vec<String>,
) -> Result<Response, String> {
    blocking(move || {
        let _busy = ReleaseBusy::take()?;
        Ports::locate()?.release_setup(&package, confirmed, approve_download, replaces)
    })
    .await
}
#[tauri::command]
pub(crate) async fn release_approve(
    package: String,
    expect_plan: String,
    confirmed: bool,
) -> Result<Response, String> {
    blocking(move || {
        let _busy = ReleaseBusy::take()?;
        Ports::locate()?.release_approve(&package, &expect_plan, confirmed)
    })
    .await
}
#[tauri::command]
pub(crate) async fn release_remove(package: String, confirmed: bool) -> Result<Response, String> {
    blocking(move || {
        let _busy = ReleaseBusy::take()?;
        Ports::locate()?.release_remove(&package, confirmed)
    })
    .await
}

#[cfg(test)]
#[path = "ports_tests.rs"]
pub(crate) mod tests;

#[path = "ports_share.rs"]
pub(crate) mod share;

fn core_error(error: impl std::fmt::Display) -> String {
    error.to_string()
}
