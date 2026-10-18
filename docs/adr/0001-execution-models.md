# ADR 0001: Two execution models

Status: accepted Milestone 1 implementation. Date: 2026-10-05.

The game owns simulation and gameplay traffic. nosblox prepares, verifies,
launches, supervises and restores. Passthrough uses the original executable plus
loader. A native port uses its own Rust binaries and owned content read-only.
Neither is a launcher-stepped simulation.

SkyCraft is the only executable package in this milestone. BO2Rust's separate
server and client roles, readiness file, generated client launch configuration,
multiple content modes and Cargo source recipe are schema validation only.
The CLI refuses all port execution. A source revision is metadata, not a tested
port build or completeness claim.

Amendment (2026-10-17, Emma): milestone 4 (`docs/design/ports-m4.md`) adds the
manifest value `execution: local-dev`. Such a port may be built from its pinned
source and run under that spec's supervised multi-role session (P4.5), as the
user and never elevated. BO2Rust is the first, pinned at 26e88487. Ports with
`validate-only` still never run. The original game stays a read-only content
source with no deploy ledger.

Minecraft Java is an account requirement delegated to bundled Prism. Store
registration is informational and can represent a placeholder. It is not an
installation or ownership gate. No Nostr identity is invented or created.
