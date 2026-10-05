# nosblox

Milestone 1 status: **reconnaissance complete; implementation blocked on an
acquisition specification decision**. No launcher code exists yet.

nosblox will prepare, verify, launch, supervise and restore game packages. The
original game runs passthrough mods; a separate Rust runtime runs native ports.
Each runtime owns simulation and gameplay networking.

## Checked on 2026-10-05

- Installed Steam Skyrim: file/product version **1.7.104.0**, build **24914197**.
- SkyCraft **0.1.2** release ZIP downloaded with Emma's explicit approval; its
  published SHA-256 and exact size match the downloaded artifact.
- Actual ZIP layout and bundled portable Prism **11.1.1** inspected without
  extracting files into any game installation or executing release code.
- Official compatibility sources pair Skyrim **1.7.104** with SKSE64 **2.3.1**
  and Address Library **v13**. This is source-backed compatibility, not a live test.
- Minecraft Java's Store package is registered. Its local payload is a
  placeholder stub; registration does not establish installed Java game content
  or account ownership. SkyCraft uses its own bundled Prism.

## Not working or tested yet

No Cargo workspace, manifest validation, discovery CLI, deployment, recovery,
process supervisor or restore verification has been implemented. No game was
launched. No gameplay, installation or restoration claim has been verified.

The canonical design specifies direct SKSE acquisition. The official site
currently links the matching build to Nexus; no matching direct binary was
found in the official archive or GitHub releases. Its artifact URL, exact size
and SHA-256 remain **UNRESOLVED**. Emma must decide whether manual acquisition
may also apply to SKSE before implementation continues.

See [reconnaissance evidence](docs/recon-m1.md),
[acceptance and command report](docs/report-m1.md), and [project rules](AGENTS.md).

This is an unofficial fan project, unaffiliated with Bethesda, ZeniMax,
Microsoft, Mojang or the referenced mod and launcher authors. Players provide
their own legitimately obtained games. AI assisted the reconnaissance and
documentation; all verification claims describe checks actually performed.

This repository is local only. No remote was created and nothing was pushed.
