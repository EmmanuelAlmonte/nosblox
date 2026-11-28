# HX12 pin candidates (prepared 2026-11-28, not approved)

Backlog HX12: pin and list the first picks of hub-redesign.md D3 (OpenTTD, OpenRCT2,
OpenMW). Each pin is a gate-1 download approval (AGENTS.md). This page lists what each
upstream publishes today so Emma can approve or refuse per file. Nothing here is a pin:
`registry/catalog/` is unchanged, and a pin is written only after an approved download
whose measured bytes and SHA-256 match.

Pinned releases accept `.zip` and `.7z` archives only (`ports/release.rs`,
`ArchiveFormat`). Platforms: Windows x64 (PC 1) and macOS on Apple Silicon (the Mac).

Sources, read 2026-11-28 (about 17:15 EST): GitHub's public releases API
(`/repos/<owner>/<repo>/releases/latest`) for OpenRCT2 and OpenMW; the OpenTTD CDN
listing `https://cdn.openttd.org/openttd-releases/15.3/`. "GitHub SHA-256" is the
`digest` GitHub computes for an uploaded release file, not a hash we measured.

## OpenTTD 15.3 (released 2026-04-04; GPL-2.0)

| Platform | File | Bytes | Published SHA-256 | URL |
|---|---|---|---|---|
| Windows x64 | `openttd-15.3-windows-win64.zip` | 11,250,350 | none found on the listing | `https://cdn.openttd.org/openttd-releases/15.3/openttd-15.3-windows-win64.zip` |
| macOS universal | `openttd-15.3-macos-universal.zip` | 15,540,074 | none found on the listing | `https://cdn.openttd.org/openttd-releases/15.3/openttd-15.3-macos-universal.zip` |

Sizes are from the CDN listing; the Windows size also from a 1-byte range request
(`content-range: bytes 0-0/11250350`). Release page:
`https://github.com/OpenTTD/OpenTTD/releases/tag/15.3`. Runtime downloads: OpenTTD
offers free base graphics and sound on first run (hub-redesign.md, first picks table),
so the entry must declare `runtimeDownloads`.

Incident: a second 1-byte range request, for the macOS zip, was answered with the whole
file (HTTP 200, not 206). curl read about 15.5 MB and discarded it to `/dev/null`;
nothing was kept or hashed. That was an artifact fetch without gate-1 approval, made by
the agent by mistake. No further requests to artifact URLs were made.

## OpenRCT2 v0.5.7 (released 2026-11-01; GPL-3.0)

| Platform | File | Bytes | GitHub SHA-256 | URL |
|---|---|---|---|---|
| Windows x64 | `OpenRCT2-v0.5.7-windows-portable-x64.zip` | 82,158,608 | `c8759848d0035a5de41985c5c6b8adb69aa197731f28a6f7e7441830912b0300` | `https://github.com/OpenRCT2/OpenRCT2/releases/download/v0.5.7/OpenRCT2-v0.5.7-windows-portable-x64.zip` |
| macOS universal | `OpenRCT2-v0.5.7-macos-universal.zip` | 115,868,444 | `fd71e17c8ee5e8bd5887e2b1e269d7bdd0c7cee056997cdc6b55813ed395fed3` | `https://github.com/OpenRCT2/OpenRCT2/releases/download/v0.5.7/OpenRCT2-v0.5.7-macos-universal.zip` |

Upstream also publishes `OpenRCT2-v0.5.7-sha256sums.txt` (1,845 bytes); it was not
fetched. Needs the player's own RollerCoaster Tycoon 2 files (bring-your-own check).

## OpenMW 0.51.0 (released 2026-06-19; GPL-3.0+): no fitting file

| Platform | File | Bytes | GitHub SHA-256 |
|---|---|---|---|
| Windows x64 | `OpenMW-0.51.0-Windows-x64.exe` (installer) | 73,331,347 | `56f6ccda630860a3197fb10c802e047740ea92230474dc442a39674e227f9ce7` |
| macOS arm64 | `OpenMW-0.51.0-macOS-arm64.dmg` | 137,461,865 | `76bc0436413ed500dcd846a2cc3889711af948645bdd4eafd36ad16bc0c5615c` |

Neither is a `.zip` or `.7z`, so OpenMW cannot be a pinned release as built. Running an
installer is outside ports-m4.md; reading a `.dmg` would need new code and a dependency
(ADR). Options for Emma: drop OpenMW from the first picks, or approve that work as its
own row. Needs the player's own Morrowind files.

## What Emma's approval would cover

One yes per file: download that exact file from that URL, check its size and SHA-256
(against the GitHub digest where there is one), then write the catalog entry with
`acquired-by`, source URL, date, filename, bytes and SHA-256. Each entry still needs its
manifest review (licence, notices, `runtimeDownloads`, launch command) before it is
listed.
