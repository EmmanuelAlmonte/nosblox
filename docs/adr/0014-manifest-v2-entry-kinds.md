# ADR 0014: Manifest schema v2 and entry kinds

Status: implemented as data and validation only (backlog HX8). Date: 2026-11-19.
Builds on ADR 0003 (manifest v1) and ADR 0006 (payment and trust boundaries).
Specification: docs/design/hub-redesign.md sections 3.1-3.3, D5, D6 and D6b.

## Context

The hub lists more than SkyCraft and BO2Rust: source ports, engines, recompilations,
decomp ports, crossplay add-ons and tools (hub-redesign.md 3.1). Three later rows build
on the manifest: a curated catalog (HX9), bring-your-own-file checks (HX10) and pinned
upstream releases run under the ports supervisor (HX11, D5). v1 has two data models,
`kind` passthrough and port, and its port model is BO2Rust's source-build contract
(cargo build, closed role ids, `t6-*` session files). A prebuilt upstream release cannot
satisfy that contract.

## Decision

One schema file and one validator serve both versions. `schema_version` is 1 or 2.

- **v1 is unchanged.** `manifests/skycraft.json` and `manifests/bo2rust.json` stay at
  v1, with the same validation results, the same serialization and the same
  `nosblox validate` output (tests). A v1 manifest that carries any v2 field, even empty
  or `null`, is refused with `INVALID_MANIFEST`, as the strict v1 schema always did.
- **Entry kind is a new field, not a new meaning of `kind`.** `kind` stays the data
  model: where a package writes and how it runs. `entry_kind` says what the entry is
  for the hub. Migrating the two shipped manifests is a one-line data change left to
  the coordinator; until then they have no entry kind.
- **Listing data** for v2: `title`, `summary`, `licence_spdx` (an SPDX expression
  without parentheses) and `platforms` are required, and `repo` must be the upstream's
  HTTPS repository URL. `id` is the stable entry id and `version` the version label, as
  in v1. An update (HX14) is another pin of the same `id`; no ordering field is added.
- **A pinned release is the port model with a second runtime shape.** It lives in a new
  top-level `release` block (`execution: pinned-release`, pinned `artifacts`, one `run`
  target per platform) instead of the source-build `port` block. Exactly one of the two
  is present. `port.execution` keeps its v1 values; `pinned-release` there is refused.
- **Player files** (`user_files`) name accepted files by SHA-256, size, label, the HTTPS
  page the project published the hash on and the date. They hold no path.
- Lifecycle states and review records are not manifest fields. They belong to the
  catalog records HX9 builds.

## Entry kinds and data models

| Entry kind | Data model | Why |
|---|---|---|
| `mod-package` | passthrough | Files placed into an owned retail game (SkyCraft). |
| `tool` | passthrough | A dependency deployed into the game for other entries (SKSE, Address Library). |
| `source-port` | port | A separate program that runs the game from owned files or free content. |
| `engine` | port | Same as a source port (OpenMW-like, BO2Rust). |
| `recompilation` | port | A native program run from the player's own file. |
| `decomp-port` | port | Same as a recompilation. |
| `crossplay-addon` | port | The project's own netplay or multiworld program; nosblox only signals. |

Each entry kind has exactly one model; a mismatched pair is refused. A crossplay add-on
that ships as files inside a retail game would need a new row of this table and its own
review; nothing does today.

No third data model is added. Both models keep their defining boundary: passthrough
writes a detected game installation through the ledger; port runs from nosblox's own
folders under the supervisor and never writes a game. A pinned release has that port
boundary and differs only in where its program comes from. It is a separate block, not
a variant of `port`, because the `port` struct's source-build fields are read directly by
the build and session code, and the BO2Rust role and file contract does not apply to
upstream releases. The `native` kind sketched in proposed ADR 0010 (new games with their
own runtime and assets) is a different question and is not added; an entry that runs an
upstream program on free content, with no owned game, is a port whose `requires.games`
is empty.

## v2 data

- `release.artifacts`: 1 to 16 files, each with a single-name `filename`, `size`
  (1 byte to 8 GiB), lowercase SHA-256, official HTTPS `source_url`, `checked_on`
  (YYYY-MM-DD), `acquired_by` (who acquired or reviewed the pin), `acquisition`
  (`direct` or `manual`), `format` (`zip` or `7z`) and an optional `platform`
  (`windows` or `macos`; absent means every listed platform). Ids and hashes are
  distinct; a platform must be one the entry lists. These are separate from v1
  `artifacts`, which must be empty for a pinned release.
- `release.run`: exactly one per listed platform. `artifact` names a release artifact
  of that platform or a platform-neutral one; `exe` is a safe relative path inside that
  artifact's extracted folder; `args` is a list of at most 64 fixed strings. A Windows
  target ends in `.exe`; no target may be a script, shortcut, installer or shell
  (`.bat`, `.cmd`, `.ps1`, `.sh`, `.command`, `.lnk`, `.msi`, `.jar` and others).
  Arguments have no placeholders yet and refuse `{`, `}`, absolute paths and drive
  letters (also after `=`, as in `--dir=/x`), backslashes and `..` components.
- `user_files`: at most 16 requirements, each an `id`, a plain `label` and 1 to 64
  accepted files (`label`, distinct `sha256`, `size` from 1 byte to 128 GiB,
  `source_url`, `checked_on`). Port model only.
- Passthrough entries list exactly `["windows"]` and have no `release` or `user_files`.

## What v2 rejects

Every v1 refusal applies to v2 unchanged: traversal, absolute, device and UNC paths and
paths outside declared roots; unknown operations and unknown fields at every level;
`UNRESOLVED` anywhere; payment, paywall, unlock and licence-key fields and self-declared
trust or safety claims, recursively in every new block. v2 adds: catalog claims
(`lifecycle`, `review`, `reviewed_by`, `reviewer`, `curator`, `listed`, `revoked`,
`approval` and similar) anywhere, as `CATALOG_FIELDS_FORBIDDEN`; non-HTTPS or malformed
URLs and repository; malformed hashes and dates; zero or oversized sizes; duplicate ids
and hashes; and any field that could carry a command or a path on the player's PC.
Manifests stay data: no field becomes a shell command.

The v1-shaped blocks a v2 entry may still carry get the same v2 checks: top-level
`artifacts` need an HTTPS `source_url` by `https_url`, a valid date and at most 8 GiB, and
a source build's `runtime.git` must be an HTTPS URL. v1 keeps its looser checks.

Anti-cheat policy is unchanged and still enforced at admission, not validation:
`Registry::admit` refuses a policy-listed host game before a passthrough deployment
(tested for a v2 mod package). Validation does not consult the registry, as in v1. No
code calls admission for port-model entries today, so a pinned release that names a
policy-listed game has no refusal point yet; HX11 must add one before it runs anything.

## Out of scope

Running a pinned release (HX11), downloading its files, hashing a player's file
(HX10), the catalog and its records (HX9), the Updates view (HX14) and the desktop
surface. `ports::runtime::recipe` and the session code refuse a pinned-release entry
because it has no `port` block (`NOT_A_PORT`); HX11 wires it. Archive formats beyond zip
and 7z, a placeholder vocabulary for release arguments, parenthesised SPDX expressions
and a generalised passthrough launch contract (still SKSE only) are later changes.

The closed install vocabulary does not grow. D6b's `run-pinned-extractor` is not added.
v2 keeps room for it: it would be one new operation in the port model that names a
`release.run`-style pinned program of the same entry with fixed arguments and writes
only into the entry's own folder, so it reuses the `release` artifact pins and the
`run` target rules without changing any existing field.

## Consequences

- `schemas/package.schema.json` describes both versions; a Rust test keeps its closed
  lists (entry kinds, platforms, formats, execution values, size limits, v1-forbidden
  and v2-required fields) equal to the validator's constants. No JSON Schema crate is
  available, so full agreement on sample manifests was checked by hand, not by a test.
- `nosblox validate` prints `entry_kind` for v2 manifests and `execution` from
  `Package::execution()`, which includes `pinned-release`; v1 output is byte-identical.
- Capability reports, inspection and trust code read v1 `artifacts` only. A pinned
  release's files are invisible to them until HX11 and the inspect code read
  `release.artifacts`.
- `nosblox packages` still lists the two shipped manifests by name; listing from
  `registry/catalog/` is HX9's change.
