# ADR 0018: Desktop uses the port library

Accepted by Emma's consolidation request on 2026-12-04.

The desktop and CLI both read BO2Rust readiness, session state and in-game invites through
the existing local `nosblox-core` crate. The desktop declares that workspace dependency by
path. Its lockfile records the core crate's existing dependencies, including the Windows
process APIs and archive reader. The desktop uses its already locked `serde_json` version
for the allowlisted window response and SD15 request. No new external package is needed.

The detached `__port-host` remains the supervisor and publishes the session view on disk.
The desktop watcher reads fresh session state and shares preparation and manifest reads
with its own callers. The CLI forwards to the same library contracts. The launcher's
existing mutation commands and their process and permission boundaries stay in place.
