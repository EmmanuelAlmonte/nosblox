//! A lifetime lock separates the supervisor from the game processes it owns.

use super::*;
use std::{fs::TryLockError, io::ErrorKind};

const LEASE: &str = "host.lock";

pub(super) fn start(dir: &Path) -> Result<fs::File> {
    let lease = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(dir.join(LEASE))?;
    lease
        .try_lock()
        .map_err(|error| Error::new("SESSION_HOST", error.to_string()))?;
    Ok(lease)
}

fn released_lease(dir: &Path, exclusive: bool) -> Result<Option<fs::File>> {
    let path = dir.join(LEASE);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() => util::reject_link(&path)?,
        Ok(_) => return Err(Error::new("SESSION_RECORD", "Invalid session host lock")),
        // Sessions started by an older launcher did not have a lifetime lock.
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let lease = fs::OpenOptions::new().read(true).write(true).open(path)?;
    match if exclusive {
        lease.try_lock()
    } else {
        lease.try_lock_shared()
    } {
        Ok(()) => Ok(Some(lease)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

pub(super) fn host_lost(dir: &Path) -> Result<bool> {
    Ok(released_lease(dir, false)?.is_some())
}

pub(super) fn lost_error() -> Error {
    Error::new(
        "SESSION_HOST",
        "The session host ended. Stop the remaining game before playing again.",
    )
}

#[cfg(windows)]
pub(super) fn stop_windows_orphan(plan: &SessionPlan, dir: &Path) -> Result<()> {
    let mut handles = sys::recorded_orphans(plan, true)?;
    if handles.is_empty() {
        return Ok(());
    }
    write_shutdown(plan)?;
    let grace = Instant::now() + Duration::from_millis(plan.stop_grace_ms);
    loop {
        let mut live = false;
        for handle in &mut handles {
            live |= handle.exit_code()?.is_none();
        }
        if !live {
            return Ok(());
        }
        if Instant::now() >= grace {
            break;
        }
        std::thread::sleep(POLL);
    }
    write_job_ended(plan, dir)?;
    for handle in &mut handles {
        if handle.exit_code()?.is_none() {
            handle.kill();
        }
    }
    let deadline = Instant::now() + TERMINATE_WAIT;
    for handle in &mut handles {
        while handle.exit_code()?.is_none() {
            if Instant::now() >= deadline {
                return Err(lost_error());
            }
            std::thread::sleep(POLL);
        }
    }
    Ok(())
}

pub(super) fn finish_orphan(plan: &SessionPlan, mut state: SessionState) -> Result<SessionState> {
    let dir = &plan.session_dir;
    let Some(_lease) = released_lease(dir, true)? else {
        return Ok(read_state(dir)?.unwrap_or(state));
    };
    // A simultaneous Stop may already have completed recovery.
    if let Some(latest) = read_state(dir)?.filter(SessionState::terminal) {
        return Ok(latest);
    }
    if active_processes(plan, dir)?.unwrap_or(0) != 0 {
        return Err(lost_error());
    }
    let mut codes = secret::control_codes(dir);
    if let Ok(code) = secret::read_join_code(&dir.join(secret::JOIN_CODE_FILE)) {
        codes.push(code);
    }
    if !codes.is_empty() {
        let codes: Vec<_> = codes.iter().map(String::as_str).collect();
        state.code_scan = Some(match secret::scan_for_codes(dir, &codes) {
            Ok(scan) => scan.to_string(),
            Err(error) => format!("not scanned: {}", error.message),
        });
    }
    secret::remove_secrets(dir)?;
    state.phase = Phase::Finished;
    state.stop_requested = true;
    state.lobby_open = false;
    state.error = Some(StateError {
        code: "SESSION_HOST".into(),
        message: lost_error().message,
    });
    write_state(plan, &state)?;
    Ok(state)
}
