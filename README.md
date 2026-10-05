# nosblox

Milestone 1: **fixture implementation ready: 98 tests pass; Cargo test/clippy/fmt checks clean. Live gates remain pending**. SkyCraft is not installable until Emma supplies both legitimate Nexus archives and their initial pins are established.

The original game runs passthrough mods. Native Rust ports have separate content and process contracts. The launcher never owns simulation or gameplay traffic. BO2Rust validates only; this milestone never builds or launches it.

## Implemented and checked on fixtures

- Strict package schema/types; escaping paths, unknown operations and UNRESOLVED pins are refused. BO2Rust independently passes JSON Schema.
- Steam discovery, Windows executable version/SHA-256 and informational Minecraft Store detection. Its registered placeholder is not an installation or ownership requirement; Prism handles account entitlement.
- Verified cache, bounded ZIP/.7z readers and one manual component path. Synthetic PE/resources and Address Library headers exercise runtime sanity checks.
- Install/restore, touched-path pre-images, whole-tree metadata listing, repair and an opt-in deep baseline. Fault tests kill real synthetic child processes at each recorded step.
- Game/loader drift checks, suspended shell-free launch, Windows Job tree tracking, temporary hidden session keeper, per-session logs and exit evidence.
- Installation ownership and operation locks; conflicts preserve foreign bytes. The plan includes internal .nosblox-owner.json, removed after verified restore. Use the original data directory for uninstall/repair.

## Not verified on real games

No real Skyrim write, SKSE/SkyCraft launch, hidden Minecraft startup, gameplay or live uninstall has occurred. The agent acquired no Nexus components. Both initial filename/size/SHA-256 pins remain UNRESOLVED.

Observed executable: **1.7.104.0**, Steam build hint **24914197**, SHA-256 **846efccf0c1374d71f892907f46549560f2fcb0a75cb87a3eed438baa0f1402f**. Official sources advertise SkyCraft **0.1.2**, SKSE **2.3.1** and Address Library **v13** for this runtime. Compatibility sources are not a live test.

Fixture tooling: Rust/Cargo **1.99.0**, Windows x64 MSVC; zip **8.6.0**, sevenz-rust2 **0.23.0**, windows **0.58.0**. Sources/rationale are in [the dependency ADR](docs/adr/0005-dependencies.md). The core also compiles for the installed wasm32 target; native launch requires Windows. Short-lived descendant exit codes can be unavailable; whole-Job accounting gates completion. Explorer's Prism/Minecraft processes are outside the Job and are never claimed or killed by name.

## CLI

Build with the existing toolchain:

```powershell
cargo build --locked --offline
```

```text
nosblox games
nosblox validate manifests/bo2rust.json
nosblox components list
nosblox components import skse64 --file <original.7z> --establish-pin --acquired-on YYYY-MM-DD
nosblox components import address-library --file <original archive> --establish-pin --acquired-on YYYY-MM-DD
nosblox plan skycraft
nosblox install skycraft
nosblox launch skycraft
nosblox status
nosblox repair skycraft [--rollback]
nosblox uninstall skycraft
nosblox verify skycraft [--full]
```

--data-dir or NOSBLOX_DATA_DIR overrides LOCALAPPDATA/nosblox. Tests use temporary data roots. --catalog-dir selects the authored source catalog; its source-workspace location is the default. --game-dir selects a Skyrim copy whose version/hash must still match the registry.

Install/uninstall/launch show their exact target and require YES (--yes is explicit CLI consent). A missing direct artifact requires separate --approve-download after its filename/URL/size are shown. Nexus never uses this path: Emma downloads both components manually.

Opt into --full-baseline on plan/install before first write for a later deep comparison. verify --full reports unavailable if original full hashes were never recorded. Normal restore verifies path membership and every touched original hash/absence.

LOCALAPPDATA/SkyCraft may contain worlds and Prism account state. Preserve it by default; --remove-external-state requires additional confirmation after verified uninstall. Skyrim Documents/save state is never deleted.

## Scope and evidence

See [recon](docs/recon-m1.md), [tracker](docs/implementation-m1.md), [command/acceptance report](docs/report-m1.md), [review](docs/review-m1.md), [ADRs](docs/adr/0001-execution-models.md), and [notices](THIRD_PARTY_NOTICES.md). UI/Tauri, Nostr, multiplayer, port execution, extra stores/titles, publishing and virtual filesystems are outside this milestone.

[Manual acquisition instructions](docs/manual-acquisition.md) identify both exact file-page choices. Four verified test-harness folders remain outside Git because automatic approval review blocked cleanup; the report lists their paths and ownership.

Unofficial fan project, unaffiliated with Bethesda, ZeniMax, Mojang, Microsoft or referenced authors. Players provide legitimate games/accounts. AI assisted implementation and review. Untested behavior is not described as working. Local repository only: no remote or push.
