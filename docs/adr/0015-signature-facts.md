# ADR 0015: Signature facts (Authenticode and commit signatures)

Status: proposed by the TV12/HX16 lane, 2026-11-19, for the coordinator's review. For
`docs/design/verification-and-tips.md` 2.1.1 (row TV12) and
`docs/design/hub-redesign.md` 4.1 item 5 (row HX16).

## Context

The capability report (TV1) says what a file's code can do. It notes that a PE has a
certificate table (`signature-block-present`) and says nosblox does not check it.
Spec row TV12 asked for Authenticode verification and named its cost: a new `windows`
feature and an ADR. The hub redesign asks for "signature facts, when present" and, for
ports nosblox builds itself, whether the pinned commit or tag is signed (HX16).

Three constraints shape the answer:

1. Core stays network-free (spec rule 1.1). Authenticode, as Windows does it by
   default, may fetch revocation lists, missing intermediate certificates and root
   updates.
2. Nothing is ever called safe, trusted or verified as a claim about a package (rule
   1.5, hub 4.3). A signature names who signed a file, not what it does.
3. A report is a pure function of the bytes (2.1). An Authenticode answer is not: it
   depends on this PC's certificate store and clock.

## Decision

1. **A fact, not a verdict, and not part of the report.** A `SignatureFact` names one
   check (`authenticode`) and a closed result: `signed-valid`, `signed-invalid` (with
   Windows' status code; only a trust `0x800bxxxx` or crypto `0x8009xxxx` answer, any
   other code is `not-checked`/`error`), `no-embedded-signature`, or `not-checked` with a closed
   reason (`not-pe`, `inside-archive`, `too-large`, `other-platform`, `error`). It is
   kept beside the report, never inside it. `Report`, its schema version and
   `analyzer` are unchanged, so every stored report still loads and VA4's
   byte-identical reports still hold.
2. **Only `inspect` computes facts** (`reports::Options::signatures`, off by default).
   `plan`, `status`, `port-status`, `install`, `prepare` and `launch` compute none, and
   their output and data-folder behaviour are unchanged.
3. **Bound to the hashed bytes.** The file is opened again without following links,
   with share mode read only (no writer while it is open), read through that handle
   under the cap of 2.2 and hash-checked; the same handle is the `hFile` that
   `WinVerifyTrust` reads. Bytes from an archive member are `inside-archive`: there is
   no file on disk to ask about.
4. **Embedded signatures only.** `WTD_CHOICE_FILE` checks the file's own signature;
   Windows catalogs are not looked up. `TRUST_E_NOSIGNATURE` therefore cannot tell an
   unsigned file from a catalog-signed one, and the fact says so: "No embedded
   signature. Windows catalog signatures are not checked." Only the primary signature
   is asked about.
5. **Names are untrusted text.** Signer and issuer (leaf certificate simple display
   names) are read for `signed-valid` only, since anyone can write any name into a
   certificate whose chain Windows refuses. They are escaped exactly as report strings
   are, cut to 256 escaped bytes, and never used as a path, key or command. A name over
   16,384 UTF-16 units is not read.
6. **`signed-invalid` does not block.** Many legitimate mods are unsigned or
   self-signed, and an offline chain failure (`0x800b0109`, no root on this PC) is not
   evidence of tampering. A changed file after signing (`0x80096010`) is shown plainly
   with its code. Blocking stays the player's per-hash approval and the local
   blocklist. A later row may add a consent-screen warning; that is a product decision
   for Emma, not taken here.
7. **Commit signatures are present or absent, never checked.** For a port, `prepare`
   reads the pinned commit object with `git cat-file commit <rev>` from the player's
   checkout, under the same git isolation as the build plus `GIT_NO_LAZY_FETCH=1`, and
   records whether a `gpgsig`/`gpgsig-sha256` header is present
   (`present-not-checked`, with the armour format) or not (`none`), or `not-read`. No
   gpg, ssh-keygen or key store is called and no key is imported. There is no
   "verified" value: that would need a signing key pinned by the manifest from an
   official source, and no manifest field holds one. Tags are not looked up because
   the manifest has no tag field (`tag: not-named`); `catalog.rs` was out of this
   lane's scope.
8. **Storage.** `inspect` writes `<data>/reports/<sha256>.signature.json` beside each
   report it stores; `prepare` writes `<data>/ports/<pkg>/runtime/<rev>/source-signature.json`.
   Each has its own `schema_version` 1 and `deny_unknown_fields`, at most 16 KiB. A
   reader uses a fact only when its hash or rev matches and its consistency rules hold
   (for example: names only on `signed-valid`, a status code on `signed-invalid`, a
   format exactly on `present-not-checked`, names in escaped form). These are local
   same-user records, like reports.

## The no-network guarantee

Every `WinVerifyTrust` call passes exactly:

| Field | Value | Documented meaning |
|---|---|---|
| `dwUIChoice` | `WTD_UI_NONE` (2) | no UI; with the window handle `INVALID_HANDLE_VALUE`, no interactive user |
| `fdwRevocationChecks` | `WTD_REVOKE_NONE` (0) | no revocation check of the chain |
| `dwUnionChoice` | `WTD_CHOICE_FILE` (1) | one file's embedded signature, not a catalog |
| `dwStateAction` | `WTD_STATEACTION_VERIFY` (1), then `WTD_STATEACTION_CLOSE` (2) | the state is always closed, on every path (a drop guard) |
| `dwProvFlags` | `WTD_CACHE_ONLY_URL_RETRIEVAL` (0x1000) \| `WTD_REVOCATION_CHECK_NONE` (0x10) | URL-based objects (CRLs, AIA certificates) only from the local cache; no revocation check |
| `dwUIContext` | `WTD_UICONTEXT_EXECUTE` (0) | |

The test `va19_every_call_passes_no_ui_no_revocation_and_cache_only_retrieval` reads
these numbers back from the structure the code builds. The guarantee is what those
flags are documented to do. Not measured: no traffic capture was made, and whether the
cache-only flag also stops Windows' automatic root-certificate update for a chain to a
root not yet on this PC is not confirmed. Every fact therefore says "checked offline"
and "Revocation was not checked", and a chain that needs a certificate not cached here
shows as `signed-invalid` with its code rather than fetching it.

The commit read is meant to contact nothing: `cat-file` prints a stored object, and
`GIT_NO_LAZY_FETCH=1` stops a partial clone from fetching a missing one. That variable
is honoured only by a git recent enough to know it (an older git ignores it); nosblox
does not check the installed git's version, and no partial clone was tested. `prepare`
has already resolved the same commit (`rev-parse --verify <rev>^{commit}`) before this
read, so the object is normally local.

## What a fact does not mean

- `signed-valid` means Windows, on this PC, offline, accepted the embedded signature
  and the chain to a root in this PC's store. It says who signed the file. It does not
  say the file is harmless, that the signer is the project's author, that the
  certificate was not revoked, or that a person reviewed anything.
- `signed-invalid` means Windows did not accept it offline, with a code. It is not a
  malware finding.
- `no-embedded-signature` does not mean unsigned: the file may be catalog-signed.
- `present-not-checked` means a signature header exists on the commit object. Nothing
  checked it, and anyone can add such a header.
- No fact changes `evidence`, the level, an approval, the blocklist, install or launch.

## Features enabled

`crates/nosblox-core/Cargo.toml`, Windows target only, on the already-locked `windows`
0.58.0 (no new package; `Cargo.lock` unchanged after `cargo build --offline`):

```toml
windows = { workspace = true, features = ["Win32_Security_WinTrust", "Win32_Security_Cryptography", "Win32_Security_Cryptography_Catalog", "Win32_Security_Cryptography_Sip"] }
```

`Win32_Security_WinTrust` holds `WinVerifyTrust`; `Win32_Security_Cryptography` holds
`WINTRUST_DATA` and `CertGetNameStringW`; `_Catalog` and `_Sip` are needed only because
the crate puts `CRYPT_PROVIDER_DATA` and `WTHelperProvDataFromStateData` behind them.
Features unify across the workspace; they add bindings, not code that runs.

## Consequences

- `inspect --json` gains `signatures` and, for a port, `source_signature`; human
  `inspect` gains a `signature:` line per file and a `SOURCE` block for a port. Two
  CLI tests' exact key lists and stored-file lists were extended accordingly.
- `prepare` runs one more short git command and writes one more small file in the
  runtime folder; its output is unchanged and a failure is a warning.
- The desktop does not show facts yet. It can read them from `inspect --json`, or a
  later row can add them to `port-status --json` and `plan --json`.
- macOS reports `other-platform` (and `not-pe` for Mach-O). Nothing was compiled or
  run there.
- Measured once on this PC: `System32\ntoskrnl.exe` gave `signed-valid`, signer
  "Microsoft Windows", and a timestamp before the file's write time; the copy with one
  changed DOS-stub byte gave `signed-invalid` `0x80096010`.
