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
    #[serde(rename = "host-ffa")]
    HostFreeForAll,
    Guest,
}

impl FromStr for Role {
    type Err = Error;

    fn from_str(value: &str) -> Result<Self> {
        match value {
            "host" => Ok(Self::Host),
            "host-ffa" => Ok(Self::HostFreeForAll),
            "guest" => Ok(Self::Guest),
            _ => Err(Error::new(
                "PLAYTEST_ROLE",
                "Choose host, host-ffa or guest",
            )),
        }
    }
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::HostFreeForAll => "host-ffa",
            Self::Guest => "guest",
        }
    }

    pub(super) fn check(self, plan: &SessionPlan) -> Result<()> {
        let valid = plan.lobby.as_ref().is_some_and(|lobby| match self {
            Self::Host | Self::HostFreeForAll => lobby.bind.is_private() && cfg!(windows),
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
        let path = session.join(SCRIPT);
        let mode_row = match self {
            Self::Host => "2", // Domination
            Self::HostFreeForAll => "1",
            Self::Guest => return util::atomic_write(&path, include_bytes!("playtest/guest.json")),
        };
        // The pinned catalog lists Team Deathmatch, Free-for-All, then Domination.
        let script = include_str!("playtest/host.json").replace("\"@mode_row@\"", mode_row);
        util::atomic_write(&path, script.as_bytes())
    }

    pub(super) fn args(self, session: &Path) -> Vec<std::ffi::OsString> {
        let mut args = vec![
            "--frontend-script".into(),
            session.join(SCRIPT).into_os_string(),
            "--frontend-captured".into(),
            session.join(CAPTURED).into_os_string(),
        ];
        if matches!(self, Self::Host | Self::HostFreeForAll) {
            args.extend([
                "--frontend-finish-gate".into(),
                session.join(START_GATE).into_os_string(),
            ]);
        }
        args
    }
}
