//! Native port execution (docs/design/ports-m4.md). Only manifests with
//! `execution: local-dev` may run, and only through `session`. `prepared`
//! imports and checks the prepared folder those sessions read (slice 2, JF1);
//! `join` and `secret` carry the lobby host and joiner contract (JF2, JF3);
//! `remove` deletes the runtime and the prepared folder but keeps saves (P4.4).
//! `release` runs `execution: pinned-release` entries (ports-m4.md amendment HX11).
//! `active` keeps the one rev-independent folder sessions launch from; `firewall`
//! refuses a reachable lobby that would start from any other path. `diag` holds
//! the field helpers of their diagnostics records (docs/design/diagnostics.md 4.7).
//! `ingame` carries the in-game invite offers and answers of a lobby host's window
//! (SD15).

pub mod active;
pub mod control;
mod diag;
pub mod firewall;
pub mod ingame;
pub mod internet_control;
pub mod join;
pub mod playtest;
pub mod prepared;
pub mod queries;
pub mod release;
pub mod remove;
pub mod runtime;
pub mod secret;
pub mod session;
