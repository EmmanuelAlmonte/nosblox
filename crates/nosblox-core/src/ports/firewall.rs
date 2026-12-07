//! One firewall path per port (ports-m4.md P4.3, "Stable launch path").
//!
//! Windows Firewall keeps a program's inbound permission by its exact path, never by
//! its bytes. Each new path asks the player again. The firewall log of 2026-11-28 to
//! 2026-11-30 shows six such prompts for `t6-session.exe`, one per path:
//! - three for rev folders (`runtime/<rev>/`), fixed by the launch folder
//!   (`active.rs`), which itself needed the one prompt it is meant to need;
//! - one for a test data folder (`NOSBLOX_DATA_DIR` under `%TEMP%`);
//! - one for a folder created by a process inside another app's file sandbox: Windows
//!   redirected the new `%LOCALAPPDATA%\nosblox-dev` folder to
//!   `%LOCALAPPDATA%\Packages\<app>\LocalCache\Local\…`, and the firewall saw that path.
//!
//! So a lobby that other PCs reach (a non-loopback bind) starts only when its server
//! resolves, on disk, to the one path the player's firewall already knows:
//! `%LOCALAPPDATA%\nosblox\ports\<package>\active\<output>`. Anything else is refused
//! before a process starts, with `FIREWALL_PATH`, instead of popping up a new prompt.
//! Loopback lobbies (tests, one-PC profiles) bind nothing reachable and never prompt.
use super::session::{SessionKind, SessionPlan};
use crate::{Error, Result, util};
use std::path::{Component, Path, PathBuf};

/// The launch path the firewall knows for `package`'s output `relative`
/// (`release/t6-session.exe`), below the real `%LOCALAPPDATA%`.
pub fn stable_path(local_app_data: &Path, package: &str, relative: &str) -> PathBuf {
    let mut path = local_app_data
        .join("nosblox")
        .join("ports")
        .join(package)
        .join("active");
    for part in relative.split(['/', '\\']).filter(|part| !part.is_empty()) {
        path.push(part);
    }
    path
}

/// `real` and `expected` name the same file: same components, ASCII case ignored,
/// after dropping a `\\?\` prefix (the spelling `canonicalize` returns on Windows).
pub fn same_path(real: &Path, expected: &Path) -> bool {
    fn parts(path: &Path) -> Vec<String> {
        let text = path.to_string_lossy().replace('/', "\\");
        let text = text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned();
        Path::new(&text)
            .components()
            .filter(|part| !matches!(part, Component::CurDir))
            .map(|part| part.as_os_str().to_string_lossy().to_ascii_lowercase())
            .collect()
    }
    parts(real) == parts(expected)
}

/// The server of a reachable lobby must resolve to [`stable_path`] (see the module
/// comment). `real` is the server executable as the file system resolves it now.
pub fn check(plan: &SessionPlan, real: &Path, local_app_data: &Path) -> Result<()> {
    let Some(lobby) = plan
        .lobby
        .as_ref()
        .filter(|_| plan.kind == SessionKind::LobbyHost)
    else {
        return Ok(());
    };
    if lobby.bind.is_loopback() {
        return Ok(());
    }
    let relative = plan
        .outputs
        .iter()
        .map(|output| output.path.as_str())
        .find(|relative| plan.server.exe.ends_with(relative))
        .ok_or_else(|| Error::new("SESSION_RECORD", "The server is not a recorded output"))?;
    let expected = stable_path(local_app_data, &plan.package, relative);
    if same_path(real, &expected) {
        return Ok(());
    }
    let real = real.to_string_lossy();
    Err(Error::new(
        "FIREWALL_PATH",
        format!(
            "A lobby other PCs can join starts only from {}, the one path Windows Firewall already allows. This one would start from {}, and Windows would ask again. Start nosblox with its normal data folder from Explorer, not from another app's sandbox, or host on 127.0.0.1 for a test.",
            expected.display(),
            real.strip_prefix(r"\\?\").unwrap_or(&real)
        ),
    ))
}

/// [`check`] against this PC: the server as the file system resolves it, and the real
/// `%LOCALAPPDATA%` (that folder itself is never redirected). Windows only; macOS
/// keeps its firewall decision with the signed app (docs/design/macos.md).
#[cfg(windows)]
pub fn check_here(plan: &SessionPlan) -> Result<()> {
    if plan.lobby.is_none() {
        return Ok(());
    }
    let mut real_seen: Option<PathBuf> = None;
    let result = (|| {
        let local = util::local_data_root()
            .ok_or_else(|| Error::new("DATA_DIR", "LOCALAPPDATA is not set"))?
            .canonicalize()?;
        // `canonicalize` opens the file and asks Windows for its final path, which
        // shows a sandbox redirection that the spelled path hides.
        let real = plan.server.exe.canonicalize()?;
        real_seen = Some(real.clone());
        check(plan, &real, &local)
    })();
    // diagnostics.md 4.7: which path the lobby server resolves to, and the verdict.
    let exe = real_seen
        .as_deref()
        .unwrap_or(&plan.server.exe)
        .to_string_lossy();
    let mut fields = match &result {
        Ok(()) => serde_json::json!({"ok": true}),
        Err(error) => {
            let mut fields = super::diag::error(error);
            fields["ok"] = false.into();
            fields
        }
    };
    fields["exe"] = exe.strip_prefix(r"\\?\").unwrap_or(&exe).into();
    fields["session"] = plan.session_id.clone().into();
    fields["loopback"] = plan
        .lobby
        .as_ref()
        .is_some_and(|lobby| lobby.bind.is_loopback())
        .into();
    fields["stable"] = plan
        .outputs
        .iter()
        .map(|output| output.path.as_str())
        .find(|relative| plan.server.exe.ends_with(relative))
        .zip(util::local_data_root())
        .map(|(relative, local)| {
            stable_path(&local, &plan.package, relative)
                .display()
                .to_string()
        })
        .into();
    nosblox_diag::record(
        if result.is_ok() {
            nosblox_diag::Level::Info
        } else {
            nosblox_diag::Level::Error
        },
        "firewall.check",
        Some(super::diag::corr(plan)),
        None,
        fields,
    );
    result
}

#[cfg(not(windows))]
pub fn check_here(_plan: &SessionPlan) -> Result<()> {
    let _ = util::local_data_root;
    Ok(())
}
