# nosblox

Milestone 1: **live acceptance passed on 2026-10-07** on Emma's Steam Skyrim SE 1.7.104: install, SKSE and SkyCraft load, hidden Minecraft startup, launch through nosblox and exact uninstall. Players still download SKSE and Address Library themselves from Nexus; the desktop app finds and checks them. Details: [report](docs/report-m1.md#live-acceptance-2026-10-07).

Unofficial fan project; not affiliated with Bethesda, Mojang, Microsoft, Valve, SKSE, Address Library or SkyCraft authors.

nosblox aims to be a platform on Nostr for existing games (play, mod, share with friends) and new games (create, publish, play); see AGENTS.md "Product vision". The original game runs passthrough mods. Native Rust ports have separate content and process contracts. The launcher process never owns simulation or gameplay traffic.

## Current status (2026-10-25)

- Tested live, one PC: BO2Rust (M4) at BO2Rust `d60deaa7` on Emma's Steam Black Ops II, Windows 11, Rust 1.99.0, Tauri 2.12.1. nosblox built and approved the runtime, imported a seeded prepared folder, ran Play (1 server, 2 windows), hosted a lobby for a second identity on the same PC that joined from an invite with no typing, and stopped every session cleanly. Evidence: docs/backlog.md JF1P and JF7, MODLOG.md.
- Implemented, fixture-tested, not yet live on two PCs: Nostr identity and friends (M2), presence, private invites and relays (M3), and joining a friend on another PC (JF8 and S8.2 need Emma's second PC).
- Not supported yet: playing over the internet, sharing packages, native (new) games and a public catalog; see the roadmap in docs/design/architecture.md section 6.

## Implemented and checked on fixtures

- Strict package schema/types; escaping paths, unknown operations and UNRESOLVED pins are refused. BO2Rust independently passes JSON Schema.
- Steam discovery, Windows executable version/SHA-256 and informational Minecraft Store detection. Its registered placeholder is not an installation or ownership requirement; Prism handles account entitlement.
- Verified cache, bounded ZIP/.7z readers and one manual component path. Synthetic PE/resources and Address Library headers exercise runtime sanity checks.
- Install/restore, touched-path pre-images, whole-tree metadata listing, repair and an opt-in deep baseline. Fault tests kill real synthetic child processes at each recorded step.
- Game/loader drift checks, suspended shell-free launch, Windows Job tree tracking, temporary hidden session keeper, per-session logs and exit evidence.
- Installation ownership and operation locks; conflicts preserve foreign bytes. The plan includes internal .nosblox-owner.json, removed after verified restore. Use the original data directory for uninstall/repair.
- Fresh Steam discovery binds mutation to the package's canonical installation; edited ledger roots are refused. Absolute mutation targets prevent writes against the CLI's working directory.
- Original transaction intent and the game owner's plan digest also bind touched paths, pre-images and cleanup; edited ledgers cannot redirect restoration within the game tree.
- Required runtime-download declarations, source provenance and optional tip-recipient metadata. Prices/payment gates and self-declared trust/safety fields are rejected. No payment or signing behavior exists.
- Exact native-hash approval and a local blocklist at install/replay and every launch. Approval is consent, never a safety claim; revoked artifacts can still be uninstalled/restored.

## Tested on a real game (2026-10-07)

Exact tested versions: Steam Skyrim Special Edition **1.7.104.0**, SKSE64 **2.3.1** (Steam), Address Library All in One (1.7.104.0) **v13**, SkyCraft **0.1.2** with its bundled Prism. Emma acquired both Nexus archives herself; their pins are in `manifests/components.json`. Emma ran the install, launches, playtest and uninstall.

- Works: install (156 adds, 0 overwrites), SKSE start, `SkyCraft.dll ... loaded correctly`, hidden Minecraft start, `nosblox launch skycraft`, uninstall back to the byte-identical original 46 files.
- Known gap: uninstall stops when Skyrim itself created files during play (`Debug.log`, empty `Creations`, `Mods`, `Data/ShaderCache`). Emma removed them and `repair` finished the exact restore. Fixed on 2026-10-07 (fixture-tested, not yet live): uninstall now keeps and lists such files and completes; `uninstall --remove-game-additions` removes only small, new, unlinked ones.
- Not tested: `verify --full` on the real game, the desktop app's Get button and drag-and-drop in the native window, Steam offline mode, other Skyrim versions or stores (Xbox/Game Pass is unsupported by SKSE).
- AI use: code, tests and docs were written by AI agents (Claude, Codex) under Emma's direction and review. Cover art is AI-generated and original.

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
nosblox recover-sessions skycraft [--confirm-closed]
nosblox uninstall skycraft
nosblox verify skycraft [--full]
```

--data-dir or NOSBLOX_DATA_DIR overrides LOCALAPPDATA/nosblox. Tests use temporary data roots. --catalog-dir selects the authored source catalog; its source-workspace location is the default. --steam-root adds explicit discovery roots. --game-dir selects a Skyrim copy whose version/hash must still match the registry and whose canonical root must be freshly detected before mutation.

Install/uninstall/launch show their exact target and require YES (--yes is explicit CLI consent). A missing direct artifact requires separate --approve-download after its filename/URL/size are shown. Nexus never uses this path: Emma downloads both components manually.

Native artifact approval is separate: the CLI shows each name, byte size, SHA-256
and source before asking. Install accepts --approve-native as explicit consent to
the displayed hashes; --yes alone does not grant that consent. Approvals are
stored under the data directory's approvals/<sha256>.json. Changed hashes require
fresh approval. blocklist.json is local-only: {"schema_version":1,"revoked":[{"sha256":"<64 lowercase hex>","reason":"<reason>"}]}.
Malformed records fail closed; revocations offer the restore path.
Launch checks again after confirmation and keeper readiness before loader resume.

SkyCraft declares runtime code downloads: bundled Prism downloads Minecraft,
Fabric and Java on first run. These bytes escape install-time pins/checks.
Native plugins execute as the current user; the current controls are not a sandbox.

## Hidden keeper and session recovery

__session-keeper is an internal CLI command, one hidden ephemeral process per
session. Fixtures demonstrated that a named Job disappears when its last handle
closes although its game descendants still run. The keeper retains a handle,
exits when the entire Job is empty, and can finish logs/reports after CLI exit.
It never kills anything. Hidden self-spawning can trigger antivirus heuristics;
nosblox does not disable antivirus or change system settings.

Lost Running/Prepared Jobs stay blocked. A recorded Kernel-General startup event
later than session start automatically proves a reboot and records closure.
Without reboot proof, recover-sessions inspects every accessible full process
image path under the canonical game root. A running root process blocks and is
named. Only a complete empty inventory allows explicit closed-game confirmation,
followed by fresh inspection. Protected/inaccessible processes produce
InventoryUnavailable; confirmation cannot bypass this and a reboot may be needed.
No process is killed during recovery. Prism/Minecraft launched through Explorer
remain outside this ownership check and may still need closing manually.

Games receive a fixed environment allowlist and no inherited handles. Keeper and
helper spawns also inherit no handles. Secrets and nosblox internals are not
passed to games. Elevated launch/deployment is refused: run nosblox from an ordinary
unelevated terminal. Unwritable installations are reported; nosblox never elevates.

Opt into --full-baseline on plan/install before first write for a later deep comparison. verify --full reports unavailable if original full hashes were never recorded. Normal restore verifies path membership and every touched original hash/absence.

LOCALAPPDATA/SkyCraft may contain worlds and Prism account state. Preserve it by default; --remove-external-state requires additional confirmation after verified uninstall. Skyrim Documents/save state is never deleted.

## Scope and evidence

See [recon](docs/recon-m1.md), [tracker](docs/implementation-m1.md), [command/acceptance report](docs/report-m1.md), [review](docs/review-m1.md), [ADRs](docs/adr/0001-execution-models.md), [backlog](docs/backlog.md) and [notices](THIRD_PARTY_NOTICES.md). Extra stores and titles, publishing and virtual filesystems are outside the current milestones.

[Manual acquisition instructions](docs/manual-acquisition.md) identify both exact file-page choices. Five owned test/review folders remain outside Git because automatic approval review blocked cleanup; the report lists their paths and ownership.

Unofficial fan project, unaffiliated with Bethesda, ZeniMax, Mojang, Microsoft, Activision, Treyarch or referenced authors. Players provide legitimate games/accounts. AI assisted implementation and review. Untested behavior is not described as working. Private GitHub repository; no public publication.
