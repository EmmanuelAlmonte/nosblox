# nosblox Agent Guidelines

Follow the parent `AGENTS.md` when present. Current user instructions take precedence.

## Workspace & Git Hygiene

- Keep **one checkout and one build directory** per project per machine. Use Git branches; do not create additional worktrees, duplicate clones, or ZIP checkpoints. Keep machine settings in ignored local config or environment variables.
- Preserve work. Inspect branches, stashes, and uncommitted changes before destructive Git operations.
- Keep retail or extracted game files, game assets, credentials, wallet or lab data, logs, pre-images, generated output, and machine-specific paths out of Git. Use synthetic fixtures and temporary directories for tests. Clean up scratch files.
- Keep dependencies minimal. Explain new crates in the commit message.

## Spec Map

Read the relevant spec before modifying a subsystem. Report conflicts before changing a spec. Current priorities live in the [backlog](docs/backlog.md).

| Domain | Canonical spec |
| :--- | :--- |
| Execution model & trust boundaries | [Architecture](docs/design/architecture.md) |
| Native ports & supervisor | [Native ports](docs/design/ports-m4.md), [macOS](docs/design/macos.md) |
| Session lifecycle & app identity | [Session lifecycle](docs/design/session-lifecycle.md) |
| Social, signing & multiplayer | [Social](docs/design/social-m2.md), [Remote signing](docs/design/social-m2-signer.md), [Multiplayer](docs/design/multiplayer-m3.md) |
| Hub & local catalog | [Hub redesign](docs/design/hub-redesign.md) |
| Verification, tips & regtest lab | [Verification and tips](docs/design/verification-and-tips.md) |

## Security Boundaries

These boundaries have no runtime overrides.

- The launcher never forwards game bytes, runs game simulation or authority, or bypasses DRM, anti-cheat, or copy protection.
- `nosblox` holds no wallet, funds, or wallet secrets. Keep `zap-lab` off by default and in standard and distributed builds. Lab builds accept only regtest invoices and use the fixed local endpoints in the spec.
- Probes, automated tests, and second profiles bind only `127.0.0.1`. Windows LAN lobbies run only from the installed active port path. Refuse elevated launches and writes. Never change firewall rules.
- Manifests contain data only. Reject commands and paths escaping declared roots. Acquired native artifacts require user consent. Pinned local builds use output hash and blocklist checks at activation and launch.

## Verification

- Run `scripts/check.sh` after changes and report passes, failures, and skips.
- Record fixture and live evidence separately. Keep UI and multiplayer acceptance open until live-verified.
- Update [the backlog](docs/backlog.md) in the same commit when task status changes.

## Approval Gates

Get explicit approval before:

1. Pushing to `origin`.
2. Downloading external artifacts (give the exact filename, official URL, and byte size) or writing to a real game installation.
3. Launching real games outside the pinned local BO2Rust workflow.
4. Installing toolchains or system packages, changing OS settings, or signing into accounts.
5. Any real Lightning provider contact, wallet invoice, or payment. Only the approved private regtest lab is exempt.
