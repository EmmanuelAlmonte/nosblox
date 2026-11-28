# nosblox picks: the curated catalog

The catalog of hub-redesign.md 3.2 to 3.4 and D7a (backlog HX9). It is data in this
repository, shipped with the app the same way `manifests/` and `registry/games.json`
are: the CLI reads it from `<catalog dir>/registry/catalog/` (`--catalog-dir`, the
repository root by default; the desktop sets `NOSBLOX_CATALOG_DIR`). nosblox never
fetches it, never polls an upstream and never publishes anything. Code:
`crates/nosblox-core/src/hub.rs`. Every file here is validated by a test that runs over
this folder (`cargo test -p nosblox-core --test hub`).

## Layout

```text
registry/catalog/
  README.md               this file
  index.json              {"schema": "nosblox-catalog/v1", "entries": [ids in display order]}
  <id>/
    entry.json            the entry's record (required)
    reviews.json          review records (optional; none exist today)
    revocations.json      revocation records (optional; none exist today)
    pins/<file>.json      manifests of pins other than the current one (optional)
```

Nothing else is allowed: an unknown file, a link, a folder without an index line or an
index line without a folder fails validation. Each file is at most 1 MiB.

The current pin's manifest is always `manifests/<id>.json`, so every existing path,
test and `include_str!` keeps working and the CLI keeps loading the same file. When a
newer pin becomes current, the older pin's manifest moves to `<id>/pins/`.

## entry.json (`nosblox-catalog-entry/v1`)

Curator-side data, separate from the manifest.

- `id`: the folder name and the manifest `id`. `list` and `show` are reserved.
- `display_kind`, `title`, `summary`, `platforms`: listing data for entries whose
  manifests are all schema v1 (they have none of their own). Required then; refused
  when any pin is v2, whose manifest carries them. `display_kind` must use the
  manifest's data model (ADR 0014 table); a passthrough entry lists exactly `windows`.
- `note`: optional plain text on how the entry got its state.
- `current`: the version of the listed pin nosblox offers now. Required when any
  release is listed, and it must name a listed release.
- `releases`: 1 to 64 release records, each with a `version` and a `state`.

### Lifecycle (hub-redesign.md 3.3)

States, exactly: `candidate`, `evaluated`, `pinned`, `listed`, `update-pending`,
`revoked`. Allowed transitions, and no others: candidate to evaluated, evaluated to
pinned, pinned to listed, listed to update-pending, update-pending to pinned, listed to
revoked.

The state lives on each release record. A new upstream release of a listed entry is its
own `update-pending` record: it never replaces the listed pin, which stays installable,
and nosblox does not offer it until it has been evaluated, pinned and listed. An
optional `history` (`[{state, on, by}]`) must start at `candidate` or `update-pending`,
follow only the transitions above and end at the release's state. Only the two entries
shipped before the catalog existed (SkyCraft, BO2Rust) may be recorded at `listed`
without a history; nothing earlier is back-filled.

- Not pinned (`candidate`, `evaluated`, `update-pending`): `noted_by`, `noted_on`,
  optional `upstream_url` (HTTPS) and `note`. No manifest, artifacts or pinner.
- Pinned (`pinned`, `listed`, `revoked`): `manifest`, `artifacts`, `pinned_by`,
  `pinned_on` and `evidence` (where the who and when come from). `artifacts` is exactly
  the manifest's artifact pins as `{id, sha256}` (v1 `artifacts` and v2
  `release.artifacts`); a v1 artifact may add `acquired_by`. A source build (BO2Rust)
  pins no artifact; its `source_rev` must equal the manifest's `port.runtime.rev`.
  The manifest must validate (v1 or v2) and its `id` and `version` must match.
- A revoked release needs a revoked hash among its artifacts or its own `revocation`
  (`{reason, on, by}`); a release that pins a revoked hash must be `revoked`.

Only an entry with a current listed pin can be installed, fetched, prepared or launched
(`NOT_LISTED` otherwise). The same gate covers `release setup`, `release approve`,
`release play` and `user-file check`; for those four a missing `registry/catalog`
folder also refuses (fail closed). Stop, remove, status, plan, uninstall and
`user-file forget` stay usable for any entry. Other entries are visible with their state.

## reviews.json (`nosblox-catalog-reviews/v1`)

`{"reviews": [{sha256, reviewer, on, read, note?}]}`: who looked at which exact artifact
hash on which date, and what they read, from this closed list: `upstream-identity`,
`maintainer-signals`, `install-scripts`, `build-scripts`, `capability-report`,
`diff-since-last-review`, `licence`. A review is an opinion with a date, never a
verdict, and never a field a package sets about itself (manifest v2 refuses those
keys). The hash must be one this entry pins.

## revocations.json (`nosblox-catalog-revocations/v1`)

`{"revocations": [{sha256, reason, on, by}]}`. A bundled revocation blocks install,
replay, approval and every launch of that exact hash, through the same check as the
local blocklist; uninstall, restore and repair-rollback stay available. The hash must
be one this entry pins. A revoked entry stays visible with its reason.

## Rules for every file

Closed vocabularies and no unknown fields; dates `YYYY-MM-DD`; hashes 64 lower-case
hex; bounded text without control characters; `UNRESOLVED` anywhere fails; duplicate
ids, versions, reviews and revocations fail. No string may use the words safe, secure,
malware-free, virus-free, clean, trusted, certified, guaranteed or sandboxed
(hub-redesign.md 4.3). Never invent a version, URL, hash, reviewer or date: a record
states what happened, with its evidence.
