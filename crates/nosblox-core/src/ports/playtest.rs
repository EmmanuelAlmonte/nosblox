//! One-shot interactive setup using the pinned client's native frontend driver.
use super::session::{SessionKind, SessionPlan};
use crate::{Error, Result, util};
use serde::{Deserialize, Serialize};
use std::{net::Ipv4Addr, path::Path, str::FromStr};

pub const CAPTURED: &str = "playtest-captured.marker";
pub const START_GATE: &str = "playtest-start.marker";
const SCRIPT: &str = "playtest-frontend.json";
const REV: &str = "b135b2fab0322575ee4f1292534410cbe1982e72";

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Host,
    Guest,
}

impl FromStr for Role {
    type Err = Error;

    fn from_str(value: &str) -> Result<Self> {
        match value {
            "host" => Ok(Self::Host),
            "guest" => Ok(Self::Guest),
            _ => Err(Error::new("PLAYTEST_ROLE", "Choose host or guest")),
        }
    }
}

impl Role {
    pub(super) fn check(self, plan: &SessionPlan) -> Result<()> {
        let valid = plan.lobby.as_ref().is_some_and(|lobby| match self {
            Self::Host => lobby.bind.is_private() && cfg!(windows),
            Self::Guest => lobby.bind == Ipv4Addr::LOCALHOST && cfg!(target_os = "macos"),
        });
        if plan.package != "bo2rust"
            || plan.rev != REV
            || plan.kind != SessionKind::LobbyHost
            || plan.clients.len() != 1
            || !valid
        {
            return Err(Error::new(
                "PLAYTEST_CONTRACT",
                "Playtest requires the approved BO2Rust pin, a private Windows host and loopback Mac guests",
            ));
        }
        Ok(())
    }

    pub(super) fn write_script(self, session: &Path) -> Result<()> {
        let steps = match self {
            Self::Host => include_bytes!("playtest/host.json").as_slice(),
            Self::Guest => include_bytes!("playtest/guest.json").as_slice(),
        };
        util::atomic_write(&session.join(SCRIPT), steps)
    }

    pub(super) fn args(self, session: &Path) -> Vec<std::ffi::OsString> {
        let mut args = vec![
            "--frontend-script".into(),
            session.join(SCRIPT).into_os_string(),
            "--frontend-captured".into(),
            session.join(CAPTURED).into_os_string(),
        ];
        if matches!(self, Self::Host) {
            args.extend([
                "--frontend-finish-gate".into(),
                session.join(START_GATE).into_os_string(),
            ]);
        }
        args
    }
}
