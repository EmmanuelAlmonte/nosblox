# ADR 0003: Manifest v1 and manual components

Status: implemented; live component pins pending. Date: 2026-10-05.

Use one JSON Schema and strict Rust types with kind passthrough or port. A package
has exactly its own model. Unknown fields/operations and UNRESOLVED are rejected.
Passthrough operations are extract-to, copy and require-file. The observed stock
SkyCraft INI needs no edit, so ini-set is not implemented.

All writes refer to a declared game root and safe relative paths. Archives decode
into bounded memory; entries do not write into installations. Reject traversal,
absolute/device/UNC paths, alternate streams, reserved Windows names, reparse/
symlink/hardlink archive entries and case collisions. Native launch is a fixed,
hash-verified executable and argument list with no shell. Port recipes are data
and cannot execute in Milestone 1.

SkyCraft's five measured archive members are Data-relative. SKSE's native loader
and runtime DLL need game-root copy operations; its Data files preserve their
observed relative layout. Address Library databases go to Data/SKSE/Plugins.
Member mappings are established from the actual manually supplied archives and
recorded with hashes before installation is possible.

Emma approved one permanent manual path for SKSE and Address Library. The source
record includes the official page and human steps. Emma downloads the original
archive. A CLI import re-detects the game executable and validates the actual
loader PE version, runtime DLL member and Address Library runtime database before
establishing filename, exact bytes, SHA-256 and acquired-by/source/date provenance.
Every later acquisition must match all pinned fields. No Nexus downloader,
scraping, account key or challenge bypass exists.

The official SKSE resource source encodes release 2.3.1 as numeric Windows
FILEVERSION **0.2.3.1**. Validate that numeric tuple, not an assumed 2.3.1.0.
The expected runtime DLL convention comes from the official IdentifyEXE/loader
sources; its actual member must be present in the supplied archive. Address
Library's format follows its author's binary writer; a module's optional .exe
suffix is normalized when matching the detected Skyrim executable.

Components and package records both carry pins; disagreement blocks installation.
Until both manual files arrive, explicit UNRESOLVED markers keep SkyCraft invalid
and non-installable. First acquisition establishes the exact pin as Emma directed; it is
not represented as independent publisher-signature verification.

Provenance requires source repository URL, actual commit, licence identifier and
safe notices path. Optional tipRecipients contain a format-checked public key,
positive weight and author/porter/upstream/component role; no signing or payment.
runtimeDownloads is required. True requires description and source pages.
SkyCraft declares Prism's Minecraft/Fabric/Java downloads, which escape the
install-time pins. Prices, payment gates and self-declared trust/safety fields are
rejected recursively in both Rust validation and JSON Schema.
