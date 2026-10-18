//! Native port execution (docs/design/ports-m4.md). Only manifests with
//! `execution: local-dev` may run, and only through `session`.

pub mod runtime;
pub mod session;
