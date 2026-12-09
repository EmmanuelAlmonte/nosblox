//! One-shot interactive setup using the pinned client's native frontend driver.
use super::session::{SessionKind, SessionPlan};
use crate::{Error, Result, util};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, net::Ipv4Addr, path::Path, str::FromStr};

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
        util::atomic_write(&session.join(SCRIPT), self.script().as_bytes())
    }

    fn script(self) -> Cow<'static, str> {
        let (mode_row, rules) = match self {
            Self::Host => ("2", ""), // Domination
            // Edit Game Rules follows Change Game Mode. The pinned Free-for-All
            // default is 30, and moving left five times sets the lowest limit, 5.
            Self::HostFreeForAll => (
                "1",
                r#"{"op":"expect_screen","screen":"SetupGame"},
                {"op":"step","down":true},
                {"op":"expect_focus","index":2},
                {"op":"activate"},
                {"op":"expect_screen","screen":"Rules"},
                {"op":"cycle","setting":"score_limit","steps":-5},
                {"op":"escape"},
                {"op":"expect_screen","screen":"SetupGame"},"#,
            ),
            Self::Guest => return include_str!("playtest/guest.json").into(),
        };
        // The pinned catalog lists Team Deathmatch, Free-for-All, then Domination.
        include_str!("playtest/host.json")
            .replace("\"@mode_row@\"", mode_row)
            .replace("\"@rules@\",", rules)
            .into()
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn only_the_free_for_all_playtest_lowers_the_score_limit() {
        for (role, expected) in [(Role::Host, None), (Role::HostFreeForAll, Some(-5))] {
            let script: Value = serde_json::from_str(&role.script()).unwrap();
            let steps = script["steps"].as_array().unwrap();
            let expected =
                expected.map(|steps| json!({"op":"cycle", "setting":"score_limit", "steps":steps}));
            assert_eq!(
                steps.iter().find(|step| step["op"] == "cycle"),
                expected.as_ref()
            );
        }
    }
}
