//! Native port execution (docs/design/ports-m4.md). Only manifests with
//! `execution: local-dev` may run, and only through `session`. `prepared`
//! imports and checks the prepared folder those sessions read (slice 2, JF1).

pub mod prepared;
pub mod runtime;
pub mod session;
