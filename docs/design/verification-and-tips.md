# Mod verification and zap tips

Status: specification, 2026-11-14 (coordinator). Emma's request, 2026-11-14: "focus on
improving and implementing the Nosblox mods validation/verification and zaps tipping
features."

- **Verification (sections 0 to 2, the TV rows and VA checks): build from this text
  plus its corrections.** Four critics reviewed the first draft (55 findings, each
  checked by a second agent) and the verification findings are applied here. An audit
  on 2026-11-15 then found 54 further gaps (13 that would block an implementer). They
  are not applied to this text: Emma asked for building, not more polishing. They are
  in `%LOCALAPPDATA%\codex-bg\reviews\vt\audit-gaps.md`; where a fix there and this
  text disagree, the fix wins.
- **Zap tips (sections 3 and 4, the ZT rows and ZA checks): build from this text plus
  the critics' zap findings.** The zap client is written in Rust in `nosblox-social`,
  with the `lightning-invoice` and `qrcode` crates (Emma, 2026-11-15: "Yes, download",
  and after a comparison with the NDK, "Yes, use Rust"; 3.14 and ADR 0012). The editor
  that applied the findings was cut off part-way through these sections, and the ZA
  rows are still the first draft. The findings are in
  `%LOCALAPPDATA%\codex-bg\reviews\vt\critique\` (`index.md`, then `NN.md`; "Better
  fix", when present, replaces "Proposed fix"). Where a zap finding's fix and this text
  disagree, the fix wins, under these decisions: an anonymous zap names the configured
  default relays and its receipt watch runs on its own keyless relay client (finding
  09); the test dialer, resolver, clock and accepted network are constructor arguments
  of the zap client, never configuration (finding 05), with one TLS config function
  and no `dangerous()` verifier (finding 06); the invoice check uses
  `lightning-invoice`, never an in-house parser; the history keeps the recipient for
  every mode; source files are flat (`zap.rs`, `zap_*.rs`).
- The lane that builds a section corrects its text to match what was built, in the
  same change.

## 0. Where the code stands (read-only map, 2026-11-14)

Six read-only agents mapped the code before this was written. What they found:

- Approval is by SHA-256 and size in `<data>/approvals/<sha256>.json`
  (`crates/nosblox-core/src/trust.rs`). The record is closed (`deny_unknown_fields`).
  Nothing lists approvals, and nothing manages `<data>/blocklist.json` except tests.
- "Native" is decided by a hard-coded rule in `deploy::native_artifacts`: artifact ids
  `skycraft` and `skse64`, extensions `exe`, `dll`, `asi`. `SkyCraft-Minecraft.zip`
  (36 PE files and 51 JARs) is covered only by the outer archive hash. Counting the
  release archive as layer 1, its deepest JARs sit at layer 4 and nothing is deeper
  (measured 2026-11-14). Every declared port output is native.
- No code reads a PE import table, a Java class file or a Mach-O file. `pe_version`
  (components.rs) parses PE headers only and writes the member to a temporary file;
  that pattern is not reused.
- The desktop shows the literal trust level `Unverified` (or `Blocked` for a revoked
  hash) and hard-coded capability prose for SkyCraft. The mock shows fixture levels.
- A tip dialog exists for the mock only, behind the flag `features.tips`. The real API
  returns no recipients and throws for prepare and pay. No zap, LNURL, BOLT11, QR or
  HTTP code exists in any crate.
- `nostr` 0.45.5 builds a zap request (`nips::nip57::ZapRequestData`). It has no
  anonymous variant, no receipt validator and no invoice parser.
- `tipRecipients` is empty in both real manifests. No real package can be tipped until
  a creator's own key is added from an official source.
- Profiles deliberately drop `lud16` (`types.rs`), so no Lightning address is stored.
- `status` takes no package and prints one item per ledger; a port never appears in it.
  `plan bo2rust --json` is the port plan and has no `required_approvals`.
- The desktop rebuilds `port-status` through `status_view`
  (apps/desktop/src-tauri/src/ports.rs), a fixed template: a member it does not name is
  dropped.
- The archive readers in `components.rs` are private and fail the whole archive on the
  first bad entry. `cache::read_local` refuses a file with more than one link, and
  cargo hard-links every build output.
- The desktop sets `allow_loopback_ws` from an environment variable in debug builds,
  and the Mac app in use is a debug build (docs/design/macos.md).

## 1. Rules that stay

1. Core (`nosblox-core`) stays network-free and never holds Nostr keys. Zap code lives
   only in `crates/nosblox-social` and the desktop app. The identity key never leaves
   the backend: the window never holds it.
2. No payment code is reachable from the CLI, a game, a mod, a port, port-sdk or a deep
   link. A tip starts in the nosblox window, by the player (ADR 0006).
3. nosblox holds no funds and no wallet secret. This slice has no NWC, no vault and no
   spending authority on the PC.
4. Manifests keep rejecting payment fields and trust self-claims. A level or a report is
   computed by nosblox from the exact bytes; a package can never state one.
5. Nothing is ever called safe, scanned-clean, virus-free or malware-free. A report
   says what code can do. An approval is consent. A level names evidence.
6. Zaps never change catalog order, trust, friends, presence, invites or
   recommendations. Install and launch never look at payment state.
7. A provider is contacted only after the player presses Continue in the tip dialog,
   having been shown each provider domain. No prefetch. This is stricter than
   architecture 4.10 ("after the user opens the zap dialog"): the provider host is
   chosen by the recipient, and social-m2 already refuses remote images for the same
   IP address leak.
8. Tests use synthetic bytes, loopback sockets and temporary folders. No test or agent
   contacts a real Lightning provider, and no test or agent pays or opens an invoice.
9. Every AGENTS.md rule outside the lines section 7 lists stays in force: the approval
   gates, manifests are data, typed signing only (docs/design/social-m2.md), and ADR
   0007's dependency set (no new npm package; `package-lock.json` does not change).
   Every test and every agent run of the CLI passes `--data-dir` set to a temporary
   folder (or a temporary `SocialConfig.data_dir`). No lane runs any nosblox command
   against the default data folder or a real game folder. Fixtures are synthetic bytes
   built in the test, hosts under `.test`, and keys generated in the test or taken from
   published specification test vectors (BOLT 11, NIP and LUD examples), plus the
   synthetic TLS test keys of ZA2b. No report made from a real artifact, no invoice
   from a real provider and no real person's Lightning address is committed.

## 2. Verification

### 2.1 Capability report (TV1)

A new portable module in `nosblox-core`, `inspect`, reads the exact bytes of an
artifact and reports what the code is able to do. It never executes, loads, extracts to
disk or shells out. It does no file IO: callers pass bytes (2.2). It has no dependency
beyond those the crate already has. Section 5 fixes the file names.

Entry point (names fixed so lanes can work in parallel):

```rust
pub fn analyze(name: &str, bytes: &[u8]) -> Report;          // never fails, never panics
pub fn analyze_with(name: &str, bytes: &[u8], limits: &Limits) -> Report;
```

`Limits` holds every numeric bound of this section (sizes, counts, the layer limit and
the budgets), so tests can lower them.

A parse problem is a finding inside the report (`analysis: "partial"` or `"none"` with
a `reason` code), never an error and never a reason to refuse an install by itself.

**Format.** `format` is decided by content, never by file name. The rows are tested in
table order:

| Format | Detected by | Slice 1 |
|---|---|---|
| `pe` | `MZ`, `e_lfanew`, `PE\0\0`, from the start of the file | imports analysed (PE32 and PE32+) |
| `class` | `CAFEBABE` and a class-file major version of 45 or more | constant pool analysed |
| `macho` | `FEEDFACE`/`FEEDFACF` either byte order, or fat `CAFEBABE` with fewer than 45 architectures | recognised, **not analysed** (`reason: "format-not-analysed"`), row TV7 |
| `elf` | `\x7fELF` | recognised, not analysed (`reason: "format-not-analysed"`) |
| `sevenz` | 7z signature | members analysed, nested archives followed |
| `zip` (includes JAR) | no start signature above, and a ZIP end record | members analysed, nested archives followed |
| `unknown` | anything else | `analysis: "none"`, `reason: "format-not-analysed"`; empty input gives `reason: "empty"` |

A ZIP end record means the signature `PK\x05\x06` in the last 65,557 bytes whose
comment length ends exactly at the end of the file (the search in
`components::guard_zip_directory`). A bare scan for the signature is not enough.

Every file and every member is also tested for a ZIP end record, whatever its
`format`:

- When a file whose `format` is not `zip` has one, the ZIP is opened too. Its members
  are analysed and counted in `members`, the note `archive-appended` is added, and
  `format` keeps the start format. The file's own analysis (PE imports, class constant
  pool, 7z members) still runs.
- When an end record is present but the archive cannot be opened, the note
  `archive-unreadable` is added and `analysis` is at most `partial` with
  `reason: "malformed"`. A member in this state is also counted in `skipped`.
- A member that is both a start format and a ZIP is counted once under its start format
  and once under `archives`.

**PE.** Read the import directory (data directory 1) and the delay-load import
directory (data directory 13) through the section table. No export directory is read
(row TV13). Record each imported DLL (lower-cased ASCII) and function name; an import
by ordinal is recorded as `<dll>#<ordinal>`. Record machine (`x64`, `x86`, `arm64`,
`other`), `exe` or `dll`, and whether a certificate table is present (data directory
4: "a signature block is present; nosblox does not check it").

- All RVA, size and offset maths is checked u64 arithmetic and every read uses `get`.
  A wrap or a range outside the file ends that walk as `partial`/`malformed`; what was
  read before is kept.
- An RVA maps through the first section, in table order, whose virtual range holds it.
  A directory or name RVA that maps to no section is `partial`/`malformed`.
- A name longer than 256 bytes is cut to 256 bytes, matched on those bytes (every
  table entry is shorter) and the walk continues; `analysis` stays `full`. A name with
  no terminator inside the file ends the walk as `partial`/`malformed`.
- Only a count cap (96 sections, 512 imported DLLs, 16,384 imported functions) ends
  the walk as `partial`/`bounds`; imports read before the cap are kept.
- A non-zero data directory 14 (CLR header) gives `partial`/`format-not-analysed` and
  the note `managed-code-not-analysed`. Native imports are still reported. The .NET
  analysis of architecture 4.11 is not built in this slice.
- `high-entropy-section`: a section with `IMAGE_SCN_MEM_EXECUTE` set and at least
  4,096 bytes of raw data in the file, whose Shannon entropy over byte values is at
  least 7.2 bits per byte (a nosblox threshold).
- `packer-section`: a section name, with trailing NULs removed, that equals exactly
  (case-sensitive) one entry of a closed list kept in the PE table file: `UPX0`,
  `UPX1`, `UPX2`, `.aspack`, `.themida`, `.vmp0`, `.vmp1`, `.MPRESS1`, `.MPRESS2`,
  `.petite`. This list is not pinned from a source; the coordinator confirms it before
  the TV1 lane starts.

**Class files and JARs.** Parse the constant pool only (bounded: at most 65,535
entries, declared by the format). Collect class references and method references
(class name plus method name).

- Pool entries are numbered 1 to count-1. Sizes by tag (JVMS 4.4; no copy is pinned in
  this repository, so the TV1 lane checks them against the published table): 1 = u2
  length plus that many bytes; 3, 4 = 4 bytes; 5, 6 = 8 bytes and take two slots; 7, 8,
  16, 19, 20 = 2 bytes; 9, 10, 11, 12, 17, 18 = 4 bytes; 15 = 3 bytes.
- An unknown tag, an entry or length past the end of the file, an index that is 0,
  past the pool or the second slot of a Long or Double, or a target with the wrong tag
  ends the parse as `partial`/`malformed`, keeping what was read.
- Method references are tags 10 and 11, resolved only as Methodref -> Class -> Utf8
  and Methodref -> NameAndType -> Utf8, with the tag checked at each step. Nothing
  else is followed.

**Containers.** `inspect` walks ZIP, JAR and 7z archives itself, in memory, member by
member, with the numeric bounds of the guarded reader (`MAX_ENTRIES` 16,384 entries,
`MAX_TOTAL_BYTES` 512 MiB per archive, `MAX_FILE_BYTES` 128 MiB per member). It may
share those constants and `bounded_decode`, `guard_seven_header` and `guard_coder`
(made `pub(crate)`). It does not call `read_archive`, `read_archive_bytes`, `read_zip`,
`read_seven_zip`, `Admission` or `guard_zip_directory`: they return every member
decoded, fail the whole archive on the first bad entry and apply path checks.

- Layers. The bytes passed to `analyze` are layer 1. Archives at layers 1 to 4 are
  opened and their members analysed. An archive found inside a layer-4 archive is
  recognised by signature or end record only and is not opened: it counts as `skipped`
  and adds the note `nested-too-deep`.
- Names are labels. Members are analysed by content and never selected by name.
  `inspect` applies no path check (`validate_rel`, device names, case or prefix
  collisions, link attributes). An entry is a directory only when its declared size is
  0; an entry with data is analysed whatever its name.
- A member is skipped (counted in `skipped`, note `members-skipped`) only when it is
  encrypted, its compression method is not supported by this build (the `zip`
  dependency decodes stored and deflate only), its declared size is over 128 MiB, it
  does not decode to exactly its declared size, it fails its checksum, or the
  per-archive 512 MiB total or a cross-layer budget is spent. The rest of the archive
  is still analysed.
- An archive is not opened when it has more than 16,384 entries, when a 7z header,
  block or dictionary limit is broken, or when its directory is encrypted or
  malformed. At layer 1 the report is `analysis: "none"` with `reason: "bounds"` or
  `"malformed"`. When nested, the parent counts it in `skipped`.
- ZIP: count the central-directory records with a walk that checks only structure, the
  entry limit and encryption flags. If that count differs from `ZipArchive::len()`,
  members share a name and the crate has collapsed them: add the note
  `duplicate-member-names`.
- Budgets across all layers: 65,536 members and 1 GiB of decoded bytes. Before a ZIP
  member is decoded, its declared size is checked against the remaining byte budget.
  Before a 7z block is decoded, the block's unpack size is checked the same way. A
  member or block that does not fit is not decoded: its members count as `skipped` and
  `truncated: true` is set. Decoded bytes are charged when decoded and stay charged.
  The decoded bytes of one member are dropped before the next sibling is read.
- A container is `full` only when no member was skipped, no budget was hit, no name
  was duplicated, and every member recognised as `pe`, `class`, `macho` or `elf` is
  itself `full`. Otherwise it is `partial`, never `full`. Members of `unknown` format
  do not lower it.
- Nothing is written to disk.

**Capabilities.** A closed set of ids. The mapping tables live in one file each for PE
and JVM (`inspect_pe.rs`, `inspect_jvm.rs`, section 5), and every accepted name has a
test.

| Id | Plain text shown to the player | PE evidence (imports) | JVM evidence (references) |
|---|---|---|---|
| `network` | use the network | `ws2_32.dll`, `wsock32.dll`, `winhttp.dll`, `wininet.dll`, `urlmon.dll`, `dnsapi.dll`, `mswsock.dll` (any import from one of them) | `java/net/Socket`, `ServerSocket`, `DatagramSocket`, `HttpURLConnection`, `java/net/http/`, `java/nio/channels/SocketChannel`, `URL.openConnection`, `URL.openStream`, `io/netty/` |
| `process-start` | start other programs | `CreateProcess*`, `ShellExecute*`, `WinExec`, C runtime `system`, `_wsystem`, `_spawn*`, `_exec*`, `_wspawn*`, `_wexec*` | `Runtime.exec`, `ProcessBuilder` |
| `process-injection` | read or change another program's memory | `CreateRemoteThread*`, `WriteProcessMemory`, `ReadProcessMemory`, `VirtualAllocEx`, `NtWriteVirtualMemory`, `NtMapViewOfSection`, `QueueUserAPC`, `SetThreadContext`, `RtlCreateUserThread`, `SetWindowsHookEx*` | none |
| `credential-store` | read saved Windows passwords and protected data | `CredRead*`, `CredEnumerate*`, `CryptUnprotectData`, `LsaRetrievePrivateData`, any import from `vaultcli.dll` | none |
| `service-control` | install or control Windows services | `CreateService*`, `OpenSCManager*` | none |
| `registry-write` | change Windows registry settings (one way a program can start with Windows) | `RegSetValue*`, `RegCreateKey*`, `RegSetKeyValue*` | none |
| `dynamic-code` | load more code while running | (note only, see below) | `URLClassLoader`, `ClassLoader.defineClass`, `MethodHandles$Lookup.defineClass`, `Unsafe.defineClass`, `Unsafe.defineAnonymousClass`, `javax/script/` |
| `native-library` | load native libraries | (not applicable) | `System.load`, `System.loadLibrary`, `Runtime.load`, `Runtime.loadLibrary`, `com/sun/jna/`, `java/lang/foreign/` |

**Matching.** `*` and short class names are shorthand in this document only. Each
mapping file lists every accepted name in full, and matching is exact and
case-sensitive. A name that only starts like a listed one never matches
(`_execute_onexit_table`, `java/net/SocketAddress`).

PE function rows match the imported function name under any DLL (API-set and C runtime
DLL names vary). An import by ordinal never matches a function row. Expansions:

| Shorthand | Accepted names |
|---|---|
| `CreateProcess*` | `CreateProcessA`, `CreateProcessW`, `CreateProcessAsUserA`, `CreateProcessAsUserW`, `CreateProcessWithLogonW`, `CreateProcessWithTokenW` |
| `ShellExecute*` | `ShellExecuteA`, `ShellExecuteW`, `ShellExecuteExA`, `ShellExecuteExW` |
| `_spawn*`, `_exec*`, `_wspawn*`, `_wexec*` | each prefix with exactly one of the suffixes `l`, `le`, `lp`, `lpe`, `v`, `ve`, `vp`, `vpe` (32 names) |
| `CreateRemoteThread*` | `CreateRemoteThread`, `CreateRemoteThreadEx` |
| `NtWriteVirtualMemory`, `NtMapViewOfSection` | each also under its `Zw` name: `ZwWriteVirtualMemory`, `ZwMapViewOfSection` |
| `SetWindowsHookEx*` | `SetWindowsHookExA`, `SetWindowsHookExW` |
| `CredRead*` | `CredReadA`, `CredReadW`, `CredReadDomainCredentialsA`, `CredReadDomainCredentialsW` |
| `CredEnumerate*` | `CredEnumerateA`, `CredEnumerateW` |
| `CreateService*` | `CreateServiceA`, `CreateServiceW` |
| `OpenSCManager*` | `OpenSCManagerA`, `OpenSCManagerW` |
| `RegSetValue*` | `RegSetValueA`, `RegSetValueW`, `RegSetValueExA`, `RegSetValueExW` |
| `RegCreateKey*` | `RegCreateKeyA`, `RegCreateKeyW`, `RegCreateKeyExA`, `RegCreateKeyExW`, `RegCreateKeyTransactedA`, `RegCreateKeyTransactedW` |
| `RegSetKeyValue*` | `RegSetKeyValueA`, `RegSetKeyValueW` |
| note `loads-libraries-at-runtime` | `LoadLibraryA`, `LoadLibraryW`, `LoadLibraryExA`, `LoadLibraryExW`, `GetProcAddress`, `LdrLoadDll`, `LdrGetProcedureAddress` |

Every other function in the capability table (`WinExec`, `system`, `_wsystem`,
`WriteProcessMemory` and so on) is one exact name.

PE DLL rows mean any import from that DLL, by name or by ordinal. They match the base
name of the recorded DLL: lower-cased, directory part (`/` or `\`) removed, trailing
dots removed, then one trailing `.dll` removed. `evidence` keeps the recorded
lower-cased name unchanged. The DLL rows are `ws2_32`, `wsock32`, `winhttp`, `wininet`,
`urlmon`, `dnsapi`, `mswsock` and `vaultcli`.

JVM: the mapping file holds full internal names. A class entry matches a class
reference whose whole name is equal. An entry ending in `/` matches any class whose
name starts with it. A `Class.method` entry matches a method reference with exactly
that class and that method name, any descriptor. Expansions:

| Capability | Accepted names |
|---|---|
| `network` | `java/net/Socket`, `java/net/ServerSocket`, `java/net/DatagramSocket`, `java/net/HttpURLConnection`, `java/nio/channels/SocketChannel`, `java/net/URL.openConnection`, `java/net/URL.openStream`; prefixes `java/net/http/` and `io/netty/` |
| `process-start` | `java/lang/Runtime.exec`, `java/lang/ProcessBuilder` |
| `dynamic-code` | `java/net/URLClassLoader`, `java/lang/ClassLoader.defineClass`, `java/lang/invoke/MethodHandles$Lookup.defineClass`, `sun/misc/Unsafe.defineClass`, `sun/misc/Unsafe.defineAnonymousClass`, `jdk/internal/misc/Unsafe.defineClass`, `jdk/internal/misc/Unsafe.defineAnonymousClass`; prefix `javax/script/` |
| `native-library` | `java/lang/System.load`, `java/lang/System.loadLibrary`, `java/lang/Runtime.load`, `java/lang/Runtime.loadLibrary`; prefixes `com/sun/jna/` and `java/lang/foreign/` |

**Notes.** A second closed set, shown as limits of the analysis, not as capabilities:

| Id | Set when |
|---|---|
| `loads-libraries-at-runtime` | a PE imports a name of that expansion; the import list is then not the whole picture |
| `delay-imports` | a PE has a delay-load import directory |
| `ordinal-imports` | a PE imports by ordinal |
| `no-imports` | a PE has no import and no delay-load import |
| `high-entropy-section`, `packer-section` | the PE rules above |
| `signature-block-present` | a PE has a certificate table; nosblox does not check it |
| `managed-code-not-analysed` | a PE has a CLR header |
| `uses-reflection` | JVM: any class reference under `java/lang/reflect/`, a method reference to `java/lang/Class.forName` or `java/lang/ClassLoader.loadClass`, or a method reference on `java/lang/invoke/MethodHandles$Lookup` whose method name starts with `find` (the one prefix rule on a method name). The reference list is then not the whole picture. This is the slice 1 form of architecture 4.11's "heavy reflection"; obfuscation detection is not built. |
| `members-skipped` | a member was skipped |
| `nested-too-deep` | an archive below layer 4 was not opened |
| `duplicate-member-names` | ZIP members share a name |
| `archive-appended` | a file of another format also holds a ZIP |
| `archive-unreadable` | a ZIP end record is present but the archive cannot be opened |
| `truncated` | a budget was hit |
| `runtime-downloads-declared` | added by the caller from the manifest, not by the analyser |

These are signals for the player and for reviewers. SkyCraft legitimately uses the
network. The report never ranks, scores or gives a verdict.

**Strings from files.** Every string taken from a file (member path, DLL, function,
class, method) is matched against the tables raw, then escaped before it enters the
report: each byte outside 0x20-0x7E, and the backslash, becomes `\xNN`. Such strings
are display data only: they are never used as a path, a command or a URL. The CLI
prints report strings only in this escaped form.

**Report.** Serialised with serde, snake_case, `deny_unknown_fields`:

```json
{
  "schema_version": 1,
  "analyzer": 1,
  "sha256": "<64 hex>",
  "size": 4036608,
  "format": "pe",
  "analysis": "full",
  "reason": null,
  "pe": { "machine": "x64", "kind": "dll", "imported_dlls": 12, "imported_functions": 310 },
  "capabilities": [
    { "id": "network", "count": 9, "evidence": ["ws2_32.dll!connect", "winhttp.dll!WinHttpOpen"] }
  ],
  "notes": ["loads-libraries-at-runtime"],
  "members": null
}
```

- `analysis`: `full`, `partial` or `none`. `reason` is a fixed code when it is not
  `full`: `format-not-analysed`, `malformed`, `bounds`, `too-large`, `empty`. When
  several apply, to a file or through a container's members, the first of `bounds`,
  `malformed`, `format-not-analysed` wins.
- `evidence` holds at most 8 entries per capability, sorted, each at most 300 bytes and
  cut at an escape boundary: `<dll>!<function>` for PE, `<class>.<method>` or `<class>`
  for JVM, prefixed with the member path and ` > ` when it comes from inside a
  container.
- `count` is the number of distinct evidence entries (member path plus import or
  reference) before the cap of 8 and before the 300-byte cut.
- `members` (any file in which an archive was opened or found):
  `{ "total", "analysed", "pe", "class", "archives", "skipped", "truncated" }`.
  `total` counts file members across all layers, inner archive files included.
- `capabilities` and `notes` are sorted by id. The same bytes always give the same
  report.
- `analyzer` is bumped whenever a table or parser change can alter a report.

### 2.2 Where the bytes come from, and storage (TV2)

A report is bound to exact bytes. The caller reads the bytes once into memory, hashes
that buffer, compares the hash with the pinned or recorded SHA-256, and passes the same
buffer to `inspect::analyze`. When the hash differs, no report is returned or stored:
the `capability-report` outcome is `not-available` and `hash-pin` is `mismatch` (2.4).

| Artifact | Bytes read from | Read by | When |
|---|---|---|---|
| Source archive, and a passthrough member to write | the cached archive (`<data>/cache/<sha256>`), decoded in memory | `cache::read_local`, cap `cache::MAX_ARTIFACT_BYTES` (512 MiB) | when the archive is cached |
| Passthrough file kept in place | the freshly detected game folder | `read_pinned`, cap `components::MAX_FILE_BYTES` (128 MiB) | when the file is present |
| Port build output | `<data>/ports/<pkg>/runtime/<rev>/<path>` | `read_pinned`, same cap | after build |

`read_pinned(root, rel, expected_sha256)` is a new function in `nosblox-core`, in the
TV2 report-store module, so `inspect` stays free of file IO:

1. Build the path with `util::safe_join(root, rel)`, where `root` is the freshly
   detected game root or `runtime::runtime_dir`. Then call `util::reject_link` on it.
2. Open once. From the open handle's metadata, require a regular file. Link count is
   not checked: cargo hard-links every build output, and `runtime::measure` and
   `deploy::file_hash` do not check it either.
3. If the length is over the cap, read nothing. The caller shows a report with
   `analysis: "none"`, `reason: "too-large"`, the recorded sha256 and the on-disk size.
   That report is never stored.
4. Otherwise read with `take(cap + 1)` in one pass. The SHA-256 of the bytes read must
   equal `expected_sha256` and the length must not exceed the cap. If not, the result
   is the hash mismatch above.

`cache::read_local`, which refuses any link count other than 1, is used by TV2 only for
`<data>/cache/<sha256>`; its existing callers are unchanged. A cached archive over its
cap is treated as too large in the same way.

**Storage.** Reports are stored at `<data>/reports/<sha256>.json` (atomic write, at
most 1 MiB; a larger report is not stored). Reports and lineage are local same-user
records, not tamper-proof evidence.

- Writers. `inspect`, `install` and `prepare` are the only writers of
  `<data>/reports/`. `plan`, `port-status`, `status`, `launch` and `fetch` never write
  there: they compute a report in memory when they hold the bytes, or read a stored
  one. Uninstall, restore and repair never read reports or lineage.
- A command that holds the hash-checked bytes always computes the report from them. A
  writer then writes it over whatever is stored, so a planted or stale file is
  replaced.
- A stored report is read only when the bytes are not available (a diff baseline, an
  archive that is no longer cached). It is used only when `schema_version` is known,
  `sha256` equals the file name and `analyzer` equals the current value. A stored
  report with another `analyzer` is never shown; as a diff baseline it gives
  `reason: "analyzer-changed"` (2.3). Any other unreadable file is treated as missing
  and shown as "not available".
- On every `install` and `prepare`, including a run where every hash is already
  approved, the report of each native artifact and of each written or kept container
  is stored before the consent prompt. A report is therefore stored before its
  approval and its lineage entry exist.
- The `preview()` call made by `install --expect-plan` computes no report. The
  `plan --json` arm adds its reports after `preview` returns, from its own
  hash-checked read of the cached archive.
- No command creates `<data>` or `<data>/reports/` except at the moment it writes a
  report or lineage file. The store constructor creates no directory (unlike
  `Cache::new`). `plan --json`, `status --json` and `port-status --json` leave the data
  folder untouched.
- A report or lineage failure (I/O, link, size bound, corrupt or unknown-schema file)
  never fails or changes install, prepare, launch, uninstall or repair. The CLI prints
  one warning on stderr (stdout stays JSON) and treats the file as missing; the next
  successful write replaces it.
- Reports are not part of `Plan`, the plan digest, the ledger or the approval record.

### 2.3 Lineage and capability diff (TV2, with 2.2)

`<data>/reports/lineage.json` records which hash was approved in each slot:

```json
{ "schema_version": 1,
  "entries": { "skycraft|Data/SKSE/Plugins/SkyCraft.dll": [ { "sha256": "...", "approved_at": "unix:1790000000" } ] } }
```

The key is `<package id>|<slot>`:

| Artifact | Slot |
|---|---|
| Source archive | `artifact:<artifact id>`, the manifest artifact id, found by matching the SHA-256 against `plan.source_artifacts[].id`; for example `skycraft|artifact:skycraft`. Never the file name: file names carry the version. |
| Written or kept passthrough file | the deployed relative path exactly as in `Plan.writes[].path` or `Plan.verified_present[].path`; for example `skycraft|Data/SKSE/Plugins/SkyCraft.dll` |
| Port output | `RuntimeOutput.path` from `RuntimeRecord.outputs`, not `NativeArtifact.name`, which is the bare file name |

`NativeArtifact` and the approval record do not change. At most 8 entries per key,
newest last (a ninth drops the oldest), at most 4,096 keys, 1 MiB.

Appending:

- Only `install` and `prepare` append, each time the native approval gate has returned
  success (`check_execution_approval` or `runtime::check_launch`), whether or not that
  run recorded a new approval. A declined or failed approval appends nothing. `plan`,
  `inspect`, `fetch` and `launch` never write lineage.
- One entry is appended for every native artifact and every written or kept container
  of that plan or runtime record (the same set as `capability_reports`), whether or
  not a report could be computed. An entry is skipped when the newest entry under its
  key already has that sha256. `approved_at` is the time the entry was appended.
- The read-modify-write runs under its own lock file `<data>/reports/lineage.lock`
  (`File::try_lock`, retried for at most 2 s), never under `operation.lock`. The file
  is written with `util::atomic_write`.
- The append is best effort (the failure rule of 2.2). On any failure, including a
  lock that stays taken, the command prints one warning on stderr and still succeeds:
  the exit code, the approval record, the plan digest and the install do not change.
  When 4,096 keys exist or the file would pass 1 MiB, a new key is not added, with the
  same warning.

**Diff.** `capability_diffs[<sha256>]` covers the same set and is always an object.
The baseline is the newest earlier entry under the same key whose hash differs. An
older entry is never used in place of a baseline whose report is missing.

```json
{ "baseline_sha256": "...", "reason": null,
  "added": ["process-injection"], "removed": [], "notes_added": [], "notes_removed": [] }
```

`reason` is a closed set. It decides which lists are computed and which fixed text the
CLI and the desktop show:

| `reason` | When | Lists | Text |
|---|---|---|---|
| `null` | both reports are `full`, have the current `analyzer`, and neither is `truncated` | all four computed | with `added` not empty: "Compared with the version you approved before, this file can now: read or change another program's memory." With `added` empty: "No listed capability was added since the version you approved before. This is not a safety result." |
| `not-fully-analysed` | both reports have the current `analyzer`, neither is `none`, and at least one is `partial` or `truncated` | `added` and `notes_added` computed; `removed` and `notes_removed` empty | the "can now" text when `added` is not empty, then "nosblox could not read all of one version. This comparison may be incomplete." |
| `not-analysed` | either report has `analysis: none` | all empty | "nosblox could not compare this file with the version you approved before." |
| `analyzer-changed` | the baseline's stored report has another `analyzer` | all empty | same as `not-analysed` |
| `baseline-report-missing` | the baseline's report is not available | all empty | same as `not-analysed` |
| `lineage-unreadable` | `lineage.json` could not be read | all empty; `baseline_sha256` is null | same as `not-analysed` |
| `no-baseline` | no earlier entry under the key | all empty; `baseline_sha256` is null | "No earlier approved version of this file to compare with." |

`added` is computed even for a `partial` report, so an update cannot hide a new
capability by making itself hard to read.

The archive diff is the version-to-version comparison for everything inside the
archive, including new, renamed and nested members that have no key of their own. The
desktop shows a container's diff with the archive that carries it. No package-wide
diff is built in this slice.

### 2.4 Evidence and level (TV3)

The level is computed by nosblox, per package, from checks that ran. It is never read
from a manifest.

```json
"evidence": {
  "level": "unverified",
  "checks": [
    { "id": "hash-pin", "outcome": "matches" },
    { "id": "local-approval", "outcome": "present" },
    { "id": "blocklist", "outcome": "not-listed" },
    { "id": "capability-report", "outcome": "ran" },
    { "id": "built-from-pinned-source", "outcome": "recorded" },
    { "id": "antivirus", "outcome": "not-run" },
    { "id": "dependency-scan", "outcome": "not-run" },
    { "id": "reproducible-build", "outcome": "not-run" },
    { "id": "curator-attestation", "outcome": "none" }
  ]
}
```

Outcomes are a closed set per check, listed worst first. The package value is the
worst value over its artifacts.

| Check | Outcomes, worst first |
|---|---|
| `hash-pin` | `mismatch`, `not-checked` (the bytes are not on this PC yet), `matches` |
| `blocklist` | `listed`, `unreadable` (the blocklist file does not load), `not-listed`. Shown as "On your own blocklist", "Your blocklist file could not be read", "Not on your own blocklist". |
| `local-approval` | `missing`, `present`, `not-needed` |
| `capability-report` | `not-available` (at least one expected report is missing), `not-analysed` (at least one has `analysis: none`), `partial` (at least one is `partial` or `truncated`), `ran` (all are `full`). Computed over every report 2.5 expects for the package: each native artifact and each written or kept container. |
| `built-from-pinned-source` | `recorded` (a port that nosblox built on this PC from the pinned commit), `not-applicable`. It is not `source-matched`, which needs an independent rebuild. |
| `antivirus`, `dependency-scan`, `reproducible-build` | `not-run` |
| `curator-attestation` | `none` |

- `level` is `blocked` only when `blocklist` is `listed`: a hash of the package is on
  the local blocklist (`REVOKED_HASH`). Everything else in this slice is `unverified`:
  nosblox has no antivirus, dependency, rebuild or reviewer evidence yet, so `scanned`,
  `source-matched` and `reviewed` cannot be reached. They stay in the vocabulary for
  later rows and the mock.
- A pin mismatch, a corrupt cache entry, game drift, a changed kept file and a port
  whose outputs fail verification are not levels. They keep their existing errors and
  fields (`PIN_MISMATCH`, `CACHE_CORRUPT`, `game_drift`, `kept_changed`,
  `built: false`) and never set `level`.
- `blocklist: unreadable` covers every other error of `TrustStore::check_hashes`
  (`INVALID_BLOCKLIST`, `PATH_ESCAPE`, `INVALID_HASH`). The level stays `unverified`,
  the command does not fail, and install and launch still refuse through the existing
  gate.
- Where `blocked` can appear. `plan --json` (passthrough) and `prepare --json` keep
  failing with `REVOKED_HASH`, `PIN_MISMATCH` and `CACHE_CORRUPT` exactly as today and
  print no `evidence`; when they succeed, `level` is `unverified` and `blocklist` is
  `not-listed`. `blocked` is reported only by `status --json` (when the existing
  `check_execution_approval` result has code `REVOKED_HASH`; `native_approved` and
  `approval_error` are unchanged) and by `port-status --json` (which calls
  `TrustStore::check_hashes` on the recorded output hashes when a runtime record
  exists; `runtime.approved` is unchanged).
- No timestamp in `evidence`: outcomes are computed when the command runs.
  Per-artifact detail stays in `required_approvals.native` and `capability_reports`.
- The desktop titles the list "What nosblox checked on this PC. These are local
  records, not a safety result." No outcome is drawn with a tick or the `ok` colour.

### 2.5 CLI surface (TV4)

The additions change no existing field or error code. `inspect`, `install` and
`prepare` write `<data>/reports/` as 2.2 states. `fetch` writes only `<data>/cache`
and `<data>/downloads`. `plan`, `status` and `port-status` write nothing.

- `plan <package> --json` for a passthrough package (today only `skycraft`) gains
  top-level members next to `required_approvals`, outside `plan` and outside the
  digest: `capability_reports` (object keyed by sha256, one report per native artifact
  and per written or kept container), `capability_diffs` (keyed by sha256, value as
  2.3) and `evidence` (2.4). When an archive is not cached yet, its artifacts have no
  report and the `capability-report` outcome is `not-available`.
  `plan bo2rust --json` (the port plan: `package`, `next`, `steps`, `remove`) is
  unchanged.
- `port-status <package> --json` gains `runtime.reports` and `runtime.diffs` (objects
  keyed by output sha256) and `evidence`. `prepare <package> --json` gains the same in
  its success output only; it still prints nothing on `NATIVE_APPROVAL_REQUIRED`. A
  port has no ledger and never appears in `status`: its reports, diffs and evidence
  are only in these two commands.
- `status --json` takes no package and stays an array with one item per ledger. Each
  item gains `evidence` (2.4), computed from that ledger's recorded plan
  (`ledger.plan`), the approval store, the blocklist and the stored reports. Plain
  `status` is unchanged.
- New `inspect <package> [--json]`: prints every report nosblox can compute now, for
  both kinds, and no `evidence`. It never downloads or approves and writes only
  `<data>/reports/`. `inspect --json` prints `{ package, reports: {<sha256>: Report},
  diffs: {<sha256>: Diff}, unavailable: [{ name, sha256, reason }] }`, where `reason`
  is one of `archive-not-cached`, `runtime-not-built`, `file-missing`, `too-large`,
  `hash-mismatch`.
- New `fetch <package> --expect-plan <digest> --approve-download [--json]` (`skycraft`
  only): the download step, apart from `install`.
  - It checks the digest against the preview exactly as `install` does
    (`PLAN_CHANGED`), runs the same blocklist check on the package's known hashes
    (`REVOKED_HASH` before any acquisition), then calls the existing `acquire` for
    each `direct` artifact that is not kept in place.
  - It never fetches a `manual` artifact, writes only under `<data>/cache` and
    `<data>/downloads`, never touches the game folder, and neither reads nor writes
    approvals, reports or lineage. It takes no `--yes` and no `--approve-native`.
  - Without `--approve-download` it returns `DOWNLOAD_APPROVAL_REQUIRED` and writes
    nothing. On success it prints
    `{"package":..,"state":"downloaded","cached":[{"filename","size","sha256"}]}` and
    exits 0.
  - `install` is unchanged: in JSON mode a missing native approval still returns
    `CONFIRMATION_REQUIRED` (exit 1). No command uses that error as a success signal.
  - No agent runs a real download: fixtures use a pre-cached archive.
- Desktop flow for an archive that is not cached, so the report can be shown before
  native consent: `plan` -> download consent -> `fetch` -> `plan` again -> show the
  reports -> native consent -> `install --approve-native`. The download step counts as
  done only when `fetch` exits 0 and the fresh plan has an empty
  `required_approvals.download`; it is never inferred from an error code.
- Human output. Before each `NATIVE APPROVAL:` line (`install` and port `prepare`) the
  CLI prints the state of that artifact's report from the table below, then the diff
  text of 2.3. It never prints a bare `can:` line. Human `plan` output prints only
  closed-set text, counts and notes; file-derived strings appear only in `inspect`
  output and in JSON, in the escaped form of 2.1.

State sentences, one per artifact, used by the CLI human output and by the desktop:

| Report | Shown |
|---|---|
| `full` with capabilities | one line, for example `  can: use the network (9), start other programs (2)`, and one line of notes |
| `full` with no capability | "None of the listed capabilities found in what nosblox read. This is not a safety result." |
| `partial` | the `can:` line and notes, then "Only part of this file could be read (<reason>). The list may be incomplete." |
| `none`, `reason: format-not-analysed` | "nosblox cannot read this kind of file yet (<format>). No capability list." |
| `none`, any other reason | "nosblox could not read this file (<reason>). No capability list." |
| no report | "No capability report: <unavailable reason>." |

### 2.6 Local blocklist commands (TV5)

`blocklist add <sha256> --reason <text> --yes`, `blocklist remove <sha256> --yes` and
`blocklist list [--json]`. They edit `<data>/blocklist.json` (schema in README.md). No
writer exists today, and the reader fails the whole file on one bad entry, which
blocks every install and launch. So:

- `add` and `remove` hold the data-directory operation lock (`Engine::lock`; `BUSY`
  when taken) for the whole read-modify-write.
- They read the current file with the normal reader. A file that does not load is
  reported and left unchanged.
- They build the new list, serialise it, and run the reader's own validation on those
  exact bytes before publishing: `schema_version` 1, lowercase 64-hex hashes, no
  duplicate hash, reason non-empty after trim, at most 4,096 bytes and free of control
  characters, whole file at most 1 MiB. A candidate that fails is refused and the file
  on disk stays byte-identical.
- Publishing uses `util::atomic_write` only (temp file, fsync, rename-replace), never a
  hard link: the reader refuses a file with more than one link on Windows and Unix.
- `add` of a hash already listed succeeds and changes nothing (the stored reason is
  kept). `remove` of a hash not listed changes nothing and says so. Removing the last
  entry writes an empty `revoked` list.

Adding a hash never deletes anything; uninstall and restore stay usable (existing
rule). A removed entry needs the same confirmation.

### 2.7 Desktop (TV8)

- The plan dialog (SkyCraft) and checklist step 3 (BO2Rust) show, per file to approve:
  the state sentence of 2.5 (with the capability list and counts for `full` and
  `partial`), the notes, and the diff text of 2.3. A report with `analysis: none` is
  never drawn as an empty capability list. Approval stays possible in every state.
- Consent is disabled until a `full` report, or the fixed `partial`, `none` or
  no-report sentence, is shown for every file to approve. Consent text stays "Approval
  is consent, not a safety verdict."
- The evidence list (2.4) is reachable from the trust badge. The badge reads
  `evidence.level` from `status --json` and `port-status --json`. A plan that fails
  with `REVOKED_HASH` shows the error as today.
- The hard-coded SkyCraft capability prose is replaced by report data plus the
  manifest's runtime-download declaration.
- When a report is not available because the archive is not cached, the dialog says
  so and offers the download step first. That step is a separate desktop bridge
  command `fetch`, which builds exactly
  `fetch <package> --expect-plan <digest> --approve-download --json`. It requires the
  download consent, always sends `--expect-plan`, and never passes `--yes` or
  `--approve-native`. The existing `install` bridge command is unchanged.
- Port backend. `port-status` reaches the window only through `status_view`
  (apps/desktop/src-tauri/src/ports.rs); TV8 extends it. The template gains
  `"reports":{}` and `"diffs":{}` under `runtime` and a top-level `"evidence":null`.
  The three members are optional: they are copied in a separate step after `project`
  (as `session.join` is), not added to its pointer list, and an absent or malformed
  member keeps the default and is never an error.
- The backend admits in `runtime.reports` and `runtime.diffs` only keys equal to a
  `sha256` in `/runtime/outputs`, at most 16 entries, each at most 64 KiB of JSON.
  Anything else is dropped and the window shows that file as "not available".
  `evidence` is admitted only as an object of at most 16 KiB.
- Checklist step 3 reads reports, diffs and evidence from `port_status` only. The
  window never reads them from the `port_prepare` result, which returns only `package`,
  `rev`, `runtimeDir`, `outputs` and `approved` to the window.
- Frontend types: `PortStatus` (types.ts), `emptyPortStatus()` (ports.ts) and the mock
  gain the same three members with the same defaults.
  `port_status_maps_into_the_desktop_types_only` is updated in the same commit.
- Remote or file-derived strings (DLL names, class names, member paths) are untrusted
  text: bounded and rendered through the existing `visibleText` and `<bdi>` helpers.

### 2.8 Later rows (not built now)

| Row | What | Why later |
|---|---|---|
| TV6 | Content-based native rule: a written file needs approval when its report shows PE, Mach-O, ELF, class files, or a container holding them, replacing the id and extension rule | changes the deploy approval gate (high risk); needs TV1 reviewed first |
| TV7 | Mach-O import analysis for the Mac's BO2Rust outputs | needs a Mac check |
| TV9 | Antivirus scan at install (Windows attachment scanning) | a real test trips Defender on Emma's PC: needs Emma |
| TV10 | Online revocation and malware reports (NIP-56) | NIP-56 `x` reports need an event that holds the file; no such events exist yet |
| TV11 | Curator attestations (NIP-32) and reproducible-build evidence | needs a verifier service and curators. NIP-32 labels target only `e`, `p`, `a`, `r` or `t`, so an attestation also needs a published release event (or URL) to label, with the artifact hashes carried as label data. No such events exist yet |
| TV12 | Authenticode verification (`WinVerifyTrust`) | needs a new `windows` feature and an ADR |
| TV13 | PE export-forwarder analysis (a DLL that forwards its exports to a listed API adds nothing to a report today) | needs its own bounds, a VA2 hostile case and `X.#ordinal` handling, and must not change `imported_functions` or `no-imports` |

### 2.9 Windows and macOS

- The analyser is portable. Every VA and ZA fixture row runs on Windows and macOS,
  including `plan` (`plan bo2rust --json` and the `plan skycraft` fixture tests are not
  platform-gated). Only live SkyCraft checks are Windows-only.
- On the Mac every BO2Rust output is Mach-O. Until TV7 its report is `analysis: none`,
  the `capability-report` outcome is `not-analysed`, the diff reason is `not-analysed`,
  and the dialog shows the fixed `none` sentence (2.5). Approval stays possible.
- Golden files take port output names from the loaded package, never a hard-coded
  `.exe`.
- Zap backend tests build the hub with `SocialHub::from_loaded`, not the Windows-only
  `new_for_tests`.

## 3. Zap tips

> **Read the status block at the top first.** This section is the design to build, a
> zap client in Rust, but the critics' findings are only partly applied to it and not
> at all to the ZA rows. The findings win where they disagree with this text.

### 3.1 Scope

Built: a tip paid from the player's own Lightning wallet. nosblox resolves the
recipient, signs the zap request, fetches the invoice, verifies it, shows it, and
reports a receipt when the recipient's provider publishes one. The player pays in a
wallet app by scanning a QR code, by a `lightning:` handoff to a wallet installed on the
PC, or by copying the invoice.

Not built: NWC, the wallet vault, "send to my device", routing rules, caps, an
allowance, a global hotkey, a tray icon, a separate tip window, zap totals, zap goals,
nutzaps, a fiat price. The mock keeps showing those options as previews through the
old trio and the mock Settings panel (3.10).

Targets:

| Target | Recipients | Notes |
|---|---|---|
| A friend | one: a contact in the follow list | the Tip action on a friend row |
| A package (row ZT11, 3.12) | the manifest's `tipRecipients` (public key, weight, role) | one total, split by weight; one invoice per recipient, paid one after another; hidden when the list is empty, which it is for both real packages today |

A real key is added to a manifest's `tipRecipients` only from the creator's official
source with Emma's approval.

Modes, chosen per tip:

| Mode | Zap request | Public receipt | Offered when |
|---|---|---|---|
| Public zap | signed by the player's identity | yes | every recipient's provider supports Nostr zaps, the identity can sign, private-only mode is off, and the player has a public read relay (3.5) |
| Anonymous zap | signed by a one-time key | yes | every recipient's provider supports Nostr zaps, private-only mode is off, and a default relay is configured (3.5) |
| Private tip | none | none | always |

### 3.2 Flow

1. **Open.** The player opens the tip dialog. The desktop calls `zap_open(target)`.
   nosblox reads each recipient's newest kind 0 from the player's read relays (on
   demand, under the tip profile rules below; the profile cache is only read, never
   written). It makes no HTTP request and no DNS lookup. It takes `lud16` or else
   `lud06`, applies the 3.4 syntax rules and the 3.3 URL and host rules offline, and
   returns per recipient: name, full npub, role, weight, Lightning address and provider
   domain (the `lud16` domain, or the host of the decoded `lud06` URL). The dialog
   lists every distinct provider domain with the fixed sentence "Continuing contacts
   <provider domain>. It will see your IP address." and a Continue button. This applies
   in private-only mode too.
2. **Resolve.** On Continue the desktop calls `zap_resolve`. Only now are the
   pay-request GETs made (3.4). The dialog then shows the allowed amount range and the
   modes on offer.
3. **Review.** The player picks one total, a comment and a mode. The desktop calls
   `zap_review`, which fixes them and returns each recipient's share (3.12). The review
   step shows every recipient with its share, full npub, Lightning address and provider
   domain, the mode, the comment, and the disclosure text for the mode (3.10). When a
   recipient's callback domain differs from its provider domain, the review step shows
   it with the same fixed sentence, before Confirm. No host is contacted that the
   player has not been shown.
4. **Confirm.** On confirm the desktop calls `zap_prepare` for one recipient at a time,
   in index order. nosblox builds and signs the zap request (3.5), calls the provider's
   callback, and verifies the invoice (3.6). An invoice that fails any check is never
   shown.
5. **Pay.** The dialog shows the verified invoice as a QR code, with "Open in wallet"
   and "Copy invoice". nosblox does not pay and never learns whether the player paid.
6. **Receipt.** For zap modes nosblox watches for a valid receipt (3.7) and shows
   "Receipt seen" when one arrives. For a private tip it says that only the player's
   wallet shows the result.
7. **Next recipient**, for a package with several (3.12). At the end the dialog lists
   which invoices were shown. It never says a split is complete.

**Tip profile.** Selecting the kind 0 is a pure function over the fetched events
(recipient key, events, cached floor) and is unit-tested directly:

- nosblox requests the recipient's kind 0 from every read relay. Only relays that
  completed the request (EOSE) count.
- An event is a candidate only if nosblox itself confirms all of: `kind` is 0; `pubkey`
  equals the recipient; its JSON is at most `MAX_METADATA_EVENT_BYTES`; `verify()`
  succeeds. The SDK is not relied on for any of these: it does not check that an event
  matches the filter. The checks run before selection.
- Among candidates the greatest `created_at` wins; on a tie, the lower event id
  (NIP-01).
- No relay completed, no candidate, or no usable `lud16` or `lud06`: no address is
  offered (`ZAP_NO_ADDRESS`) and no provider is contacted.
- If the profile cache holds this recipient with a `created_at` greater than the
  selected event's, the tip is refused with `ZAP_PROFILE_STALE` and no provider is
  contacted.
- Known limit: for a recipient not in the cache (package recipients), relays that all
  withhold the newest profile cannot be detected. The review step shows the Lightning
  address and provider domain for that reason.

### 3.3 Address policy and HTTPS client (ZT1)

LNURL requests are the only HTTP nosblox makes. They go through one small client in
`nosblox-social`, `ZapClient`, with fixed rules (architecture 4.10 "Request policy";
these are nosblox rules, NIP-57 and the LUDs do not set them):

- URL. Every URL (the `lud16` pay URL, a decoded `lud06`, a `callback`) is at most
  2,048 bytes and is parsed once. Scheme `https` only. No userinfo and no fragment.
  Port absent or 443. The parsed host is the only host resolved, validated, connected
  to and used as the TLS server name.
- Host. A DNS name: lower-cased, one trailing dot removed, at most 253 bytes, labels of
  ASCII letters, digits and hyphens, last label not all digits. No IP literal, no
  `localhost`, no single-label name, no name ending in `.local`, `.localhost`,
  `.internal`, `.lan`, `.home.arpa` or `.onion`.
- Addresses. Resolve the name, then refuse unless **every** returned address is public
  unicast. Refused IPv4 ranges: unspecified, loopback, RFC 1918, link-local, CGNAT
  `100.64.0.0/10`, `0.0.0.0/8`, `192.0.0.0/24`, `192.0.2.0/24`, `198.18.0.0/15`,
  `198.51.100.0/24`, `203.0.113.0/24`, multicast, `240.0.0.0/4`, broadcast. IPv6 is an
  allowlist: an address is accepted only inside `2000::/3` and outside `2001::/23`,
  `2001:db8::/32` and `2002::/16`. Every other IPv6 address is refused, including
  `::`, `::1`, `fc00::/7`, `fe80::/10`, `ff00::/8`, `64:ff9b::/96` and IPv4-mapped
  addresses.
- Connect to a validated address (never resolve a second time), then TLS with the
  host as server name, the bundled web roots and the `ring` provider already in use.
  TLS 1.3 only (section 4); a provider without it fails with
  `ZAP_PROVIDER_UNREACHABLE`.
- One function builds the TLS client config and takes the root store as its only
  parameter; production passes the bundled web roots. `nosblox-social` contains no
  `dangerous()` call and no custom certificate verifier.
- One `GET`, `Connection: close`, `Accept: application/json`, a fixed generic
  `User-Agent`, no `Accept-Encoding`. No cookies, no redirects (any 3xx is an error),
  status 200 only. A response with a `Content-Encoding` other than `identity` is
  refused.
- One 5-second deadline covers resolve, connect, TLS, headers and body. Headers at
  most 8 KiB, decoded body at most 64 KiB (`Content-Length` or chunked), at most 80 KiB
  read from the socket in total, a chunk-size line at most 32 bytes; then the
  connection is dropped.
- The same policy applies to the callback host, which may differ from the first host.
- Test seam. The client is behind a small trait so tests can substitute a loopback
  plain-TCP dialer, a fake resolver and a fixed clock, and can accept a test-network
  invoice prefix (3.6). These four parts are constructor arguments of the zap client
  and nothing else.
  - `ZapClient::production()` takes none of them and hard-codes the TLS dialer, the
    system resolver, the system clock and mainnet.
  - `ZapClient::with_test_parts(..)` is `#[doc(hidden)] pub`, because the tests in
    `crates/nosblox-social/tests` and the desktop's `*_tests.rs` are outside the crate
    and cannot reach its `#[cfg(test)]` items. The loopback dialer and the fake
    resolver are defined only in test code.
  - The parts are not `SocialConfig` fields. `allow_loopback_ws`, every `NOSBLOX_*`
    variable and `cfg!(debug_assertions)` never reach the zap client, and `config_from`
    reads no new variable.
  - `allow_loopback_ws` is not the pattern to copy: debug builds set it from
    `NOSBLOX_SOCIAL_ALLOW_LOOPBACK`, and the Mac app in use is a debug build.
  - `SocialHub::from_env` and `from_config` always use `ZapClient::production()`.
    Desktop tests install a test client only through a `#[cfg(test)]` hub constructor
    (the pattern of `SocialHub::from_loaded`).

### 3.4 Pay request (ZT2)

Pinned from the LNURL documents on 2026-11-14:
`https://github.com/lnurl/luds/blob/luds/06.md`, `.../12.md`, `.../16.md`.

- `lud16` is `<username>@<domain>`; the username is limited to `a-z0-9-_.` (LUD-16).
  It is at most 64 bytes and is not `.` or `..` (nosblox rules; LUD-16 sets no
  length). With the 253-byte host this keeps the pay URL under the 631 bytes that
  Bech32 with prefix `lnurl` can encode. A `+tag` part and the `@domain` shorthand are
  refused. The URL is `https://<domain>/.well-known/lnurlp/<username>`.
- `lud06` is a bech32 string with prefix `lnurl` that decodes to a URL; the URL must
  pass 3.3. Used only when `lud16` is absent. It is decoded with
  `CheckedHrpstring::new::<Bech32>` (Bech32 only; `bech32::decode` is not used because
  it also accepts Bech32m). The prefix must equal `lnurl` ignoring case, mixed case is
  refused, and the decoded bytes must be an ASCII URL. A string over 1,023 characters
  is refused.
- The response (LUD-06 step 3) must be a JSON object with `tag` equal to `payRequest`,
  a `callback` URL that passes 3.3, `minSendable` and `maxSendable` as JSON integers
  that fit u64, in millisatoshi, with `1 <= minSendable <= maxSendable`, and `metadata`
  as a string of at most 8 KiB. `commentAllowed` (LUD-12) is a number, 0 when absent.
- An error reply is `{"status": "ERROR", "reason": ...}` (LUD-06). The reason is remote
  text: it is not shown; the player sees a fixed message (`ZAP_PROVIDER_ERROR`).
- Zap support (NIP-57, `../nips/57.md` line 15): `allowsNostr` is `true` and
  `nostrPubkey` is a valid 32-byte hex public key. Otherwise only a private tip is
  offered.
- Whole-sat range per recipient, in u64 with no addition that can overflow:
  `minSat = max(1, minSendable.div_ceil(1000))` and
  `maxSat = min(1_000_000, maxSendable / 1000)` (1 to 1,000,000 is the existing
  desktop rule). If `minSat > maxSat` the pay request is refused with
  `ZAP_RANGE_EMPTY`, like any other refused pay request for that recipient, and no
  range is offered.
- Every refusal in this section has one code from 3.13. Any bech32 encode or decode
  error is a refusal (`ZAP_ADDRESS_INVALID`), never an `unwrap` or `expect`: the input
  is remote profile text.

### 3.5 Zap request (ZT3)

From NIP-57 (`../nips/57.md` lines 29-40 and 109-116):

- Kind 9734, never published to a relay. Tags: exactly one `p` (the recipient), one
  `relays` tag, `amount` (millisatoshi, as a string) and `lnurl` (the pay URL,
  bech32-encoded with prefix `lnurl`). `content` is the comment. No `e`, `a`, `k` or `P`
  tag (57.md contradicts itself on `P`; it is never sent). So the public record names
  no package.
- `relays`, public zap: the entries of `StoredSocial::effective_relays(config, privacy)`
  with `read && !private`, in list order, the first 6. This includes the default
  relays when the player has no list. It is never built from the service's `urls`
  helper, so discovery relays (`SocialConfig::discovery_relays`) and private relays
  are never named (a private relay would be sent to a third party). No recipient relay
  is added in this slice.
- `relays`, anonymous zap: exactly the configured default relays
  (`SocialConfig::default_relays`; `DEFAULT_RELAYS` in production, loopback relays in
  fixtures), in configured order, validated as today. It is never derived from the
  identity, its kind 10002, its saved relay list or its follow list, so the public
  receipt carries no relay choice of the player. A URL the player has marked private
  is still never named.
- Refusals. Private-only mode refuses both zap modes with `ZAP_PRIVATE_ONLY`.
  Otherwise an empty `relays` list refuses that mode with `ZAP_NO_RELAYS`: the public
  zap when the player has no public read relay, the anonymous zap when no default
  relay is configured. The private tip stays in every case.
- Public zap: signed through the existing `EventSigner` path, so a local key and a
  NIP-46 remote signer both work, and the remote signer's returned event is checked
  against the request. A read-only identity cannot send a public zap.
- Anonymous zap: signed by `Keys::generate()`, used once and dropped. It is never
  signed by the identity key.
- The signed event is serialised once. Those exact bytes are sent, hashed and kept.
- `lnurl`: the `lnurl` tag and the `lnurl` query value are the same string,
  `bech32::encode::<Bech32>(Hrp::parse_unchecked("lnurl"), url.as_bytes())`: lower
  case, Bech32 not Bech32m, where `url` is the pay URL requested in 3.4.
- Amount: `amountMsat = amountSat * 1000`, computed once from the reviewed share
  (3.9). That one value is the `amount` query parameter, the `amount` tag and the
  amount of invoice check 3 (3.6).
- Callback: `<callback><? or &>amount=<msat>&nostr=<event JSON>&lnurl=<bech32>`, with
  `?` when the callback has no query and `&` when it has (LUD-06 step 5). Every byte
  outside the unreserved set is percent-encoded. A private tip sends `amount` and, when
  `commentAllowed` permits, `comment` (LUD-12); it sends no `nostr` and no `lnurl`.
- The comment is at most 280 characters, and at most `commentAllowed` for a private
  tip (`ZAP_COMMENT_TOO_LONG`). For zap modes it travels inside the event.
- The zap request is one typed operation. No command accepts a kind, tags or a URL.
- Departure from architecture 4.10, which puts a local signing key in a vault. No
  vault exists. The identity key is held as it is today (DPAPI or the login keychain,
  social-m2.md and macos.md) and already signs profile, follow and invite events, so
  signing a public zap request adds no new holder of the key. ADR 0012 records this
  departure and it is reported to Emma (section 8).

### 3.6 Invoice checks (ZT4)

The reply must be a JSON object with a string `pr`. The checker takes `now` and the
accepted network as parameters. Before anything is shown (architecture 4.10; BOLT 11
pinned 2026-11-14 from
`https://github.com/lightning/bolts/blob/master/11-payment-encoding.md`):

1. At most 4,096 characters (a nosblox pre-check, applied before any parser on either
   path of section 4), Bech32 checksum (not Bech32m). Mixed case is refused. An
   all-uppercase string is lower-cased once, and only the lower-case form is kept,
   compared and shown. The network is read from the parsed human-readable part, never
   by a string-prefix test: it must be `lnbc` followed by the amount, so the currency
   is exactly `bc` (mainnet). `lnbcrt`, `lntb`, `lntbs` and every other currency are
   refused. A test network is accepted only by a client built with `with_test_parts`
   (3.3); the production client accepts `bc` alone.
2. The signature is valid: against the `n` field when present, otherwise by public-key
   recovery (BOLT 11 reader rules).
3. An amount is present and equals the requested millisatoshi exactly, whatever
   multiplier it is written with.
4. Zap modes: the `h` field is present and equals SHA-256 of the exact zap request
   bytes sent. A `d` description instead of `h` is refused.
5. Not expired: timestamp plus expiry (3600 s when `x` is absent) is at least 60 s in
   the future, and the timestamp is not more than 2 hours ahead of `now`.
6. Private tip: checks 1, 2, 3 and 5. The current LUD-06 text sets only the amount
   check for the wallet, so the description is not checked.

Codes: `ZAP_INVOICE_INVALID` for checks 1 and 2, `ZAP_INVOICE_MISMATCH` for checks 3
and 4, `ZAP_INVOICE_EXPIRED` for check 5. The invoice string is held by the backend;
the window receives it only for display and copy. The checks do not bind the payee:
TLS to the provider (3.3) is the only link between the invoice and the recipient.

Tests sign invoices with a fixed synthetic node key. The published BOLT 11 vectors are
used only with an injected `now`. The invoice test builder ships with ZT4 (step 4 of
section 5), not with step 1.

### 3.7 Receipt (ZT5)

The watch:

- Filter. nosblox subscribes on each relay in the request's `relays` tag with
  `kinds=[9735]`, `authors=[nostrPubkey]`, `#p=[recipient]`, `since` = (the earlier of
  the zap request `created_at` and the verified invoice timestamp) minus 600 s, and no
  `limit`.
- Start. The watch starts when the invoice passes 3.6, before `zap_prepare` returns
  it. A relay that fails to subscribe leaves the watch and never delays or fails
  `zap_prepare`.
- Public zap: the watch reads exactly the URLs it put in `relays`, all of them the
  player's own relays.
- Anonymous zap: the watch runs on its own relay client, built without keys
  (`RelayAuth` with `keys: None`), limited to the relays named in the request and shut
  down when the watch ends. It never answers NIP-42 AUTH and sends no filter that
  names the owner's key. A relay that demands sign-in counts as no answer. The relays
  still see the player's IP address; the disclosure says so (3.10).
- Caps. Each relay has its own stream and its own cap of 50 delivered events
  (duplicates count). Every received event is re-matched against the filter locally;
  one that fails is ignored and still counts. A relay that reaches its cap, closes or
  fails leaves the watch; the others continue. There is no shared cap.
- End. The watch ends at the first valid receipt, at the invoice expiry time, after
  10 minutes, when no relay is left, or when the dialog closes. It never holds the
  service state lock or the hub lock.

A receipt counts only when all of these hold, checked in this order, cheapest first
(stricter than NIP-57 Appendix F, lines 169-171, which sets only the provider key, the
amount and the `lnurl` checks):

- its public key is the provider's `nostrPubkey`;
- its `bolt11` tag, lower-cased, equals the invoice nosblox verified;
- the event signature is valid;
- its `description` tag parses as an event whose recomputed id (`Event::verify_id`) is
  valid and equals the id of the zap request nosblox sent; byte equality of the
  description is not required;
- that request's `lnurl` tag is the recipient's, and the invoice amount equals its
  `amount` tag.

States. nosblox does not pay and cannot know whether a payment happened, so nothing is
worded as a payment result or a failure. `zap_status` (3.9) and history (3.8) use one
closed set:

| State | Meaning |
|---|---|
| `waiting` | the watch is running |
| `receipt-seen` | a valid receipt arrived. Text: "Receipt seen: reported by the recipient's Lightning provider." It is not proof of payment (NIP-57 says the same of the preimage). |
| `watch-ended` | the watch ended with no valid receipt and the invoice has not expired |
| `invoice-expired` | the watch ended with no valid receipt and the invoice expiry has passed; the invoice is no longer shown |
| `no-receipt-expected` | a private tip |

For `watch-ended` and `invoice-expired` the dialog shows, as information and not as an
error: "No receipt was reported. nosblox cannot tell whether you paid. Check your
wallet before you tip again."

This departs from architecture 4.10 ("warns if none appears after payment"), which
assumed a payment signal that only NWC gives.

### 3.8 History (ZT6)

`<social data>/zaps.json`, bound to the identity, at most 500 entries (a 501st drops
the oldest) and 1 MiB, atomic write, closed schema: time, target kind, recipient public
key, amount, mode, provider domain, payment hash, state. No invoice string, no secret.
Local only. Removed with the identity.

- One entry per invoice shown, in every mode. Every mode stores the recipient, the
  provider domain and the payment hash. Whether anonymous and private entries should
  store less is open for Emma (section 8).
- `state` is the 3.7 set. History never keeps `waiting`: it is written as `watch-ended`
  when the dialog closes or the session ends, and a `waiting` entry found on load is
  read as `watch-ended`.
- The store takes `payment_hash` (64 hex) and `state` as caller inputs. ZT4 and ZT5
  produce them and ZT7 wires them, so the store can be built before them (section 5).

### 3.9 Desktop backend (ZT7)

Commands on the social hub; the window never sees a key and supplies no URL:

| Command | Input | Output |
|---|---|---|
| `zap_open` | `{ kind: "contact", pubkey }` or `{ kind: "package", packageId }` | `{ sessionId, recipients[] }`; each recipient: `pubkey`, `npub`, `name`, `role`, `weight`, `address`, `providerDomain`. No HTTP request and no DNS lookup |
| `zap_resolve` | `{ sessionId }` | `{ recipients[], modes[] }`; each recipient: `canZap`, `minSat`, `maxSat`, `commentMax`, `callbackDomain`. Makes the pay-request GETs |
| `zap_review` | `{ sessionId, totalSat, comment, mode }` | `{ shares: [{ recipientIndex, amountSat }] }`. No network |
| `zap_prepare` | `{ sessionId, recipientIndex }` | `{ zapId, amountSat, invoice, qr: { size, rows[] } or null, expiresAt, receiptExpected }` |
| `zap_open_wallet` | `{ zapId }` | nothing; opens `lightning:<invoice>` from the backend-held invoice |
| `zap_status` | `{ zapId }` | `{ state }`, one of the 3.7 states |
| `zap_close` | `{ sessionId }` | nothing; stops the watches |
| `zap_history` | none | entries of 3.8 |

- One open session at a time; a second `zap_open` ends the first. A session ends after
  15 minutes, on close, or when the identity changes (`ZAP_SESSION_EXPIRED`). Every
  step checks the identity is still the session's. A command without a live session
  returns the same code.
- A contact target must be in the follow list (`ZAP_TARGET_REFUSED` otherwise). A
  package target's recipients are read by the backend, never supplied by the window
  (3.12).
- Order. `zap_review` and `zap_prepare` refuse a session that has not been resolved
  (`ZAP_NOT_RESOLVED`). `zap_prepare` refuses without a successful `zap_review`, or out
  of index order (`ZAP_NOT_REVIEWED`). These refusals make no connection.
- `zap_review` checks in the backend, before any signing or connection:
  - `totalSat` is an integer from 1 to 1,000,000, and every share is inside that
    recipient's `minSat..maxSat` (`ZAP_AMOUNT_RANGE` for one recipient,
    `ZAP_SPLIT_INVALID` for a split, 3.12);
  - `mode` is in the session's `modes[]`. Otherwise the code is `ZAP_PRIVATE_ONLY` in
    private-only mode, `ZAP_NO_RELAYS` when 3.5 left that mode's `relays` empty, and
    `ZAP_MODE_UNAVAILABLE` in every other case (a provider without zap support, an
    identity that cannot sign);
  - `comment` is at most 280 characters and, for a private tip, at most every
    recipient's `commentMax` (`ZAP_COMMENT_TOO_LONG`).

  On success it fixes total, comment, mode and shares for the session. It may be
  called again only until the first `zap_prepare`.
- `zap_prepare` uses the fixed values only: the window cannot change an amount, a mode
  or a comment there. At most 3 `zap_prepare` calls per recipient per session
  (`ZAP_PREPARE_LIMIT`).
- `zap_open_wallet` takes its opener as a parameter internally. It refuses an expired
  invoice (`ZAP_INVOICE_EXPIRED`) and rechecks at the sink: lower-case letters and
  digits only, `lnbc` followed by a digit (the parsed-currency rule of 3.6), at most
  4,096 characters; then `lightning:` plus that string and nothing else.
- The sink is a new admission function in `admit.rs` beside `open_in_browser`:
  `ShellExecuteW` on Windows, `/usr/bin/open` with the one argument on macOS, no shell.
  Any sink failure returns `ZAP_OPEN_FAILED` with the fixed text "No wallet app opened.
  Scan the QR code or copy the invoice." The browser error texts are not reused. A
  successful call does not prove a wallet opened; QR and Copy stay on screen.
- Network steps do not hold the hub's identity lock.
- QR: the backend encodes the upper-cased invoice and returns the matrix as rows of
  `0` and `1` characters. `null` when the invoice does not fit; copy and handoff remain.

### 3.10 Frontend (ZT8)

- `TipApi` (the 3.9 commands) is added as `LauncherApi.zap`, implemented by `TauriApi`
  and by `MockApi` (example data, "Example code, not a real invoice"). It does not
  remove `resolveTipRecipients`, `prepareTip` and `payTip`: that trio stays as the
  mock-only preview of NWC, phone, caps and routing, and `TauriApi` keeps its stubs.
  `tests/tips.test.ts`, `tests/product-rules.test.ts` and the trio case of
  `tests/tauri-api.test.ts` stay unchanged.
- `features.tips` stays `mockMode` and is never set true in real mode. It gates only
  the old `TipDialog` (`modal === 'tip'`), Ctrl+Shift+T and the Header payment entry.
  The existing cases of `tests/production-ui.test.ts` stay unchanged.
- A new flag `features.zapTips: true` (both modes) gates the new dialog and both Tip
  actions. The new dialog is modal value `zap` with a target (contact or package) held
  in App state. It opens only from a click on a Tip action: the `review-modal`
  parameter and `reviewShortcut` never produce it.
- A Tip action on each friend row. The package Tip button changes its gate from
  `features.tips` to `features.zapTips` plus "the package has recipients" and opens
  the `zap` dialog. There is one package Tip button in each mode.
- `LauncherPackage.recipients` is removed. `LauncherPackage.tipRecipientCount: number`
  replaces it in both APIs: the real API maps it from the manifest's `tipRecipients`
  length in `mapPackage` and `portPackage`, the mock from its fixtures. The package Tip
  button shows only when the count is 1 to 8. Names, npubs and provider domains reach
  the window only in the `zap_open` result.
- Real mode shows the two methods this slice has: QR and "Open in wallet / Copy".
  NWC, caps, routing rules and "send to my phone" stay mock previews.
- The dialog follows 3.2: the provider domains with the fixed sentence before
  Continue; then the review step with each share, the full npub, the Lightning
  address, the provider domain and a differing callback domain.
- Disclosure texts in real mode. They name no package, because the 3.5 request carries
  no `e` or `a` tag, and make no friendship claim. The mock may keep its package
  wording (`visibilityText`, pinned by `tests/tips.test.ts`).

  | Mode | Text |
  |---|---|
  | Public zap | per recipient: "Public: anyone can see that you sent <amount> sats to <recipient>, along with your comment." Then: "The receipt is published to your relays. The recipient may not see it in their own app." |
  | Anonymous zap | "Anonymous: signed with a one-time key. Anyone can see the amount, the recipient and your comment. The recipient's Lightning provider and the relays see your IP address." Then: "The receipt is published to the default relays. The recipient may not see it in their own app." |
  | Private tip | the existing text: "Private: no zap request or public receipt. Check your wallet for payment status." |

- A split that stops early lists which recipients were shown an invoice and which were
  not ("n of m invoices shown; the rest were not created"). The dialog never says "tip
  complete" or "done" for a package; each part shows its own state.
- History is titled "Invoices shown". No row says "paid" or "sent". Only
  `receipt-seen` rows add "Receipt reported by the provider".
- Every string that comes from a profile or a provider (name, Lightning address,
  provider domain, callback domain) is untrusted text: rendered through `visibleText`
  or `boundedText` and `<bdi>`.
- Copy uses `navigator.clipboard` in the tip dialog only, with the select-to-copy
  fallback; the source scan in `tests/security.test.mjs` is widened to that one file.
- The QR is drawn as SVG shapes from the matrix (the CSP forbids inline styles), with a
  quiet zone, `role="img"`, and the invoice as selectable text beside it.
- Tests: add `zapTips` to the mocked flags in `tests/untrusted-text.test.ts` and
  `tests/invite-ui.test.ts`. Add a real-mode case to `tests/production-ui.test.ts`:
  the Header has no "Tip payments" entry and `modal: 'tip'` renders no dialog while
  `features.zapTips` is true.

### 3.11 Not checked by fixtures

The TLS handshake to a real provider, a real wallet scanning the QR, and a real
`lightning:` handler are not covered by fixtures. ZA2b covers the production TLS
configuration against a synthetic CA only. The first real tip is Emma's (row ZT10),
with a small amount, after everything else is reviewed: one tip to a friend whose
provider supports zaps, by QR.

The ZT10 report records the machine it ran on (the other machine is reported as not
tested live) and two results: "invoice shown and paid from her wallet" (tested or
failed) and "receipt seen" (tested only if it appears). If the fixed no-receipt text
shows instead, the receipt part is recorded as not tested and ZT10 stays open.

### 3.12 Package tips: recipients and split (ZT11)

Recipients:

- `PackageLookup::tip_recipients(id)` is added (apps/desktop/src-tauri/src/signal.rs;
  the hub already holds `packages: Arc<dyn PackageLookup>`, and tests substitute it).
  `CliPackages` implements it with the same dispatch as `CliPackages::package`:
  `Ports::manifest` for `bo2rust`, the `package_get` bridge path for `skycraft`. Any
  other id is refused (`ZAP_TARGET_REFUSED`).
- The CLI's `catalog` output is not validated, and the desktop backend does not depend
  on `nosblox-core`, so the reader checks it itself: the JSON `id` equals the requested
  id; an absent `tipRecipients` is an empty list; otherwise an array of 1 to 8 objects
  with exactly `pubkey`, `weight`, `role`; `pubkey` is 64 lowercase hex and parses as a
  public key; `weight` is an integer from 1 to 10,000; `role` is one of `author`,
  `porter`, `upstream`, `component`; no duplicate `pubkey`. Anything else is
  `ZAP_RECIPIENTS_INVALID` and no relay or provider is contacted. An empty list is
  `ZAP_NO_RECIPIENTS`.
- The limit of 8 is a tip-side rule (one provider request per recipient). Manifest
  validation is unchanged.

Split:

- The player enters one total in whole sats, 1 to 1,000,000. The backend computes
  every share; the window never sends a share. Share = floor(total * weight /
  sum(weights)); leftover sats go one each to the largest remainders, ties in manifest
  order (the arithmetic of `splitTip` in policy.ts, in u64). A contact tip is the
  one-recipient case. The 3.4 range applies to each share.
- No recipient is dropped, no weight is rescaled and no share is moved to another
  recipient.
- `zap_open` for a package is refused as a whole with `ZAP_RECIPIENT_UNAVAILABLE`,
  naming the recipient index, when any recipient has no usable `lud16` or `lud06` or
  fails a 3.2, 3.3 or 3.4 offline rule. `zap_resolve` is refused the same way when any
  recipient's pay request fails.
- `modes[]` lists a zap mode only when every recipient has `canZap` true.
- `zap_review` refuses the whole tip with `ZAP_SPLIT_INVALID` when any share is below
  1 sat or outside that recipient's `minSat..maxSat`. No invoice is fetched before the
  whole split is valid.
- If a later recipient's invoice fails, or the session expires after the first invoice
  was shown, the sequence stops and the dialog lists what was shown (3.10). The
  15-minute session limit restarts at each shown invoice.

### 3.13 Error codes

A closed set. The window shows a fixed message per code; remote text is never shown.

| Code | When |
|---|---|
| `ZAP_TARGET_REFUSED` | a contact that is not in the follow list; an unknown package id |
| `ZAP_RECIPIENTS_INVALID` | a package's `tipRecipients` fails the 3.12 checks |
| `ZAP_NO_RECIPIENTS` | a package with an empty or absent `tipRecipients` |
| `ZAP_RECIPIENT_UNAVAILABLE` | package target: a recipient cannot be resolved (3.12); names the recipient index |
| `ZAP_NO_ADDRESS` | no relay completed, no valid kind 0, or neither `lud16` nor `lud06` |
| `ZAP_PROFILE_STALE` | the selected kind 0 is older than the cached one |
| `ZAP_ADDRESS_INVALID` | `lud16` charset, length or form; `lud06` decode; any bech32 error |
| `ZAP_HOST_REFUSED` | a 3.3 URL, host or address rule, on the first host or the callback |
| `ZAP_PROVIDER_UNREACHABLE` | DNS, connect, TLS, timeout |
| `ZAP_PROVIDER_INVALID` | redirect, non-200, oversize, content encoding, not JSON, any bad field, a reply without a string `pr` |
| `ZAP_PROVIDER_ERROR` | `status: ERROR` |
| `ZAP_RANGE_EMPTY` | no whole-sat amount fits the provider's range |
| `ZAP_NOT_RESOLVED` | `zap_review` or `zap_prepare` before a successful `zap_resolve` |
| `ZAP_NOT_REVIEWED` | `zap_prepare` before a successful `zap_review`, or out of index order |
| `ZAP_AMOUNT_RANGE` | a total that is not an integer from 1 to 1,000,000; a one-recipient share outside its range |
| `ZAP_SPLIT_INVALID` | a split share below 1 sat or outside its recipient's range |
| `ZAP_COMMENT_TOO_LONG` | a comment over 280 characters, or over `commentMax` for a private tip |
| `ZAP_PRIVATE_ONLY` | a zap mode in private-only mode |
| `ZAP_NO_RELAYS` | a zap mode whose `relays` list is empty |
| `ZAP_MODE_UNAVAILABLE` | a mode that is not offered for any other reason |
| `ZAP_PREPARE_LIMIT` | a fourth `zap_prepare` for one recipient in one session |
| `ZAP_INVOICE_INVALID` | invoice checks 1 and 2 |
| `ZAP_INVOICE_MISMATCH` | invoice checks 3 and 4 |
| `ZAP_INVOICE_EXPIRED` | invoice check 5; `zap_open_wallet` on an expired invoice |
| `ZAP_SESSION_EXPIRED` | no live session, 15 minutes passed, or the identity changed |
| `ZAP_OPEN_FAILED` | the wallet sink failed |

### 3.14 The NDK was considered and not used

On 2026-11-15 Emma said "Use the NDK" (the Nostr Dev Kit, `@nostr-dev-kit/ndk`, a
TypeScript library), asked which route is updated more often and which is more secure,
and chose the Rust libraries ("Yes, use Rust"). What was measured that day (npm
registry, crates.io, GitHub and the OSV advisory database; nothing was downloaded):

| | NDK route | Rust route |
|---|---|---|
| Newest release | `@nostr-dev-kit/ndk` 3.0.3, 2026-02-23 (264 days earlier) | `nostr` 0.45.7, 2026-11-05; `lightning-invoice`, 2026-11-11; `qrcode` 0.14.1, 2024-07-05 |
| Commits in the last 90 days | 0 (last push 2026-04-16) | rust-nostr 84; rust-lightning 569; `qrcode` 0 |
| Where it runs | in the app window, which would need `https:` and `wss:` access | in the backend; the window stays limited to the app's own IPC |
| Invoice check | none: the invoice string goes straight to the app (`src/zapper/`, read in 3.0.0-beta.70; 3.0.3 not read) | `lightning-invoice` parses the invoice and verifies its signature; nosblox adds the checks of 3.6 |
| New packages | 71 npm packages, 98,594,622 bytes unpacked; the bundle imports 16 of them | 9 crates, 792,575 bytes |
| Known advisories at the versions that would be used | none | none for the 9 new crates |
| Advisories ever filed | none (with no recent activity this is not evidence of safety) | `nostr`: 8, all fixed before 0.45.5, the version in use |

Found in the same check, and independent of this choice: `rustls` 0.23.45, which the
relay transport already used, had eight low or moderate advisories. Emma approved the
update to 0.23.46 the same day (backlog row SEC1).

## 4. Dependencies

> Emma approved the `lightning-invoice` and `qrcode` download on 2026-11-15 and the
> crates are in both lockfiles. ADR 0012 has the exact current dependency lines
> (`rustls` is `=0.23.46` after a security update). The text below that calls the
> download open, and the in-house parser fallback, are from before her answer and do
> not apply.

ADR 0012 records them. These crates are already locked and on disk, and are now used
directly by `nosblox-social` for the HTTPS client and the `lnurl` tag. Exact lines for
crates/nosblox-social/Cargo.toml (explicit pins, no workspace inheritance):

- `tokio = { version = "1.53.2", features = ["rt", "time", "sync", "net", "io-util"] }`
- `tokio-rustls = { version = "=0.26.6", default-features = false, features = ["ring"] }`
- `rustls = { version = "=0.23.45", default-features = false, features = ["ring", "std"] }`
- `webpki-roots = "=1.0.9"`, `httparse = "=1.10.1"`, `bech32 = "=0.12.0"`,
  `sha2 = "=0.10.9"`

Rules:

1. Never enable `default`, `aws_lc_rs`, `aws-lc-rs`, `fips` or `prefer-post-quantum`
   on either TLS crate. A plain dependency line would turn `aws_lc_rs` on. With two
   providers on, the relay transport's `ClientConfig::builder()` (tokio-tungstenite,
   connector `None`) panics, because nothing installs a default provider.
2. `tls12` stays off. It is off today and features unify, so turning it on would also
   allow TLS 1.2 on every relay WebSocket. The LNURL client is TLS 1.3 only. If TLS 1.2
   is wanted later, ADR 0012 must record that it applies to relays too.
3. The client builds its config with
   `ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))`
   and `.with_protocol_versions(&[&rustls::version::TLS13])`, then the root store
   (production: `webpki_roots::TLS_SERVER_ROOTS`) and `with_no_client_auth()`. It never
   calls `ClientConfig::builder()`.
4. Both lock files (Cargo.lock and apps/desktop/src-tauri/Cargo.lock) are updated in
   the same commit, resolved with `--offline`. The only allowed diff is new edges in
   `nosblox-social`'s dependency list (`bech32`, `httparse`, `rustls`, `sha2 0.10.9`,
   `tokio-rustls`, `webpki-roots 1.0.9`). Any new `[[package]]`, version or checksum
   change, including `aws-lc-rs` or `aws-lc-sys`, stops the work and is reported to
   the coordinator. ADR 0012 records the lock diff.

Two choices need a download and are Emma's (asked 2026-11-14): `lightning-invoice`
0.34.2 for the invoice checks and `qrcode` 0.14.1 for the QR matrix (9 crates,
792,575 bytes from crates.io). If approved, the same crates are fetched once on each
machine (PC and Mac); the ask to Emma says so. If she declines, both are written
in-house on `bech32` and `secp256k1` (feature `recovery`), with the BOLT 11 test
vectors as fixtures. Rows ZT4, ZT5 and the QR part of ZT7 wait for the answer; nothing
else does.

The in-house invoice parser does not use `bech32::decode` or the stock `Bech32` type,
because that type refuses strings over 1,023 characters. It uses a local `Checksum`
type that copies every constant of `Bech32` (`MidstateRepr`, `CorrectionField`,
`ROOT_GENERATOR`, `ROOT_EXPONENTS`, `CHECKSUM_LENGTH`, `GENERATOR_SH`,
`TARGET_RESIDUE`) with `CODE_LENGTH = 4096`, and reads the data part with `fe32_iter`.

## 5. Risk, review and order

- Work mode: zap tips are `high_risk` (they sign with the player's identity and send
  the player's IP address to third-party hosts). The capability report is `standard`,
  with two parts reviewed as `high_risk`: `fetch`, because it shares the download
  path, and the report and lineage hook in the `install` and `prepare` approval step
  (`approve_native_hashes_output`, `prepare_port`), with a test that a corrupt or
  unwritable `lineage.json` leaves approval and install behaviour unchanged. TV6, when
  it starts, is `high_risk` (deploy approval gate).
- Review budget: one independent review of each area after implementation, one fix
  round, one recheck. Open findings after that are recorded in the backlog, not looped.
- Order, verification: (1) this spec, the lines of section 7 and the module lines,
  landed by the coordinator alone before any lane starts; (2) the analyser (TV1);
  (3) storage, diff, evidence and CLI (TV2-TV5), one serial lane; (4) desktop (TV8);
  (5) review; (6) the read-only real-artifact check (VA16).
- Order, zap tips: (1) the remaining zap findings are applied to sections 3, 4 and the
  ZA rows and audited; (2) the coordinator lands the section 4 dependency lines, both
  lock files and the `ZAP_*` error codes; (3) in parallel, the address policy and HTTPS
  client (ZT1) and the pay request, zap request and history store (ZT2, ZT3, ZT6);
  (4) invoice checks and receipt (ZT4, ZT5); (5) desktop backend and UI (ZT7, ZT8,
  ZT11); (6) review; (7) Emma's live tip (ZT10).

Shared files (step 1, coordinator only):

- The module lines in crates/nosblox-core/src/lib.rs and
  crates/nosblox-social/src/lib.rs.
- File layout is fixed and flat, so the whitelist `.gitignore` needs no new line. Core
  analyser: `crates/nosblox-core/src/inspect.rs`, `inspect_pe.rs`, `inspect_jvm.rs`.
  Social zap code: `crates/nosblox-social/src/zap.rs` plus `zap_*.rs`. Desktop backend:
  `apps/desktop/src-tauri/src/zap.rs` and `zap_tests.rs`. No new source folder: a file
  in a new folder is ignored by `.gitignore` line 2 (`*`) and would be missing from the
  commit.
- Lanes never edit `.gitignore` and never use `git add -f`. A lane that needs a path
  outside the whitelist stops and reports. Fixture vectors live in `.rs` files, or as
  JSON only in `crates/nosblox-social/tests/data/*.json` (core has no `tests/data`
  allow rule).
- crates/nosblox-social/Cargo.toml and both lock files (section 4), checked with
  `cargo metadata --locked --offline` in each workspace. After Emma's answer the
  coordinator does the same for step 4's crates. No lane edits a Cargo.toml or a lock
  file.
- The `ZAP_*` codes of 3.13 in crates/nosblox-social/src/error.rs.
- Each lane's report lists every file it created with the output of
  `git check-ignore -v --no-index <path>`: every line must show a `!` allow rule and
  none may show `.gitignore:2:*`. Before each push the coordinator repeats that check
  and runs `git status --short --ignored -- crates apps/desktop/src
  apps/desktop/src-tauri/src`; no source file may be listed as ignored.

Lanes:

- Step 2. The TV1 lane owns the synthetic PE (PE32 and PE32+, import and delay-import
  tables), class-file and nested-archive builders, in one test-support file under
  crates/nosblox-core/tests that core and CLI tests include by path. The loopback HTTP
  server for ZT1 follows `Server::raw` in
  crates/nosblox-social/tests/transport_limits.rs and needs no new tokio feature or
  dependency. ZT6 in step 2 is the store only (3.8).
- Step 3 (TV2-TV5) is the only lane that edits crates/nosblox-cli/src/main.rs and
  crates/nosblox-cli/tests/cli.rs. It adds `inspect`, `blocklist` and `fetch` to the
  list in `help_exposes_requested_commands_and_hides_keeper`.
- Socket rows. ZA2, ZA2b, ZA3, ZA6, ZA8, ZA9, ZA10 and every other row that opens a
  loopback socket are run by the coordinator outside the Codex sandbox, which blocks
  sockets (docs/backlog.md).

## 6. Acceptance

Fixture checks, each with a negative control ("Control:" in the row). A TV or ZT row
is done only when every check listed against it passes, with its control, and its live
check where one is named. Every VA and ZA fixture row runs on Windows and macOS (2.9).
Fixtures are generated by the tests (rule 1.9).

| ID | Rows | Check |
|---|---|---|
| VA1 | TV1 | A synthetic PE with a known import table gives exactly the expected capabilities, counts and evidence; PE32 and PE32+; delay-load and ordinal imports; one positive case per accepted name of the 2.1 expansions. `api-ms-win-core-processthreads-l1-1-0.dll!CreateProcessW` gives `process-start`. An import DLL recorded as `WS2_32` (no extension) gives `network` with evidence `ws2_32!connect`. `ZwWriteVirtualMemory` gives `process-injection`; `LdrLoadDll` gives the note. Control: a PE importing only `_execute_onexit_table`, `_initialize_onexit_table`, `RegQueryValueExW` and `CreateProcessorGroupX` (a synthetic near-miss) reports no capability |
| VA2 | TV1 | Malformed and hostile PEs (truncated headers, out-of-range RVAs, a wrapping RVA, looping descriptors, 10,000 sections, names without a terminator) give `partial` or `none`, never a panic, an unbounded read or a count above the stated bounds. An over-long import name followed by a listed import: both counted, `full`. A 16,385th function: `partial`/`bounds`, earlier imports kept. A CLR-header PE: `partial`, `managed-code-not-analysed`, native imports still reported. Control: each file without its defect gives `full` |
| VA3 | TV1 | A synthetic class file and a JAR give the expected JVM capabilities, one positive case per accepted name. A Long before a Methodref keeps the names correct. With no panic: a truncated pool, a Long as the last entry, an unknown tag, a Utf8 length past the end, an index outside the pool, an index to the wrong tag. A class referencing `java/lang/reflect/Method.invoke` gives `uses-reflection`; one without it does not. Control: a class referencing only `java/net/SocketAddress`, `java/net/SocketException` and `java/lang/ProcessBuilderX` (a synthetic near-miss) reports no capability |
| VA4 | TV1 | The same bytes give byte-identical report JSON; a one-byte change in an import changes the report |
| VA5 | TV2 | The caller reads the bytes once, hashes that buffer and analyses the same buffer. Fixture: record the hash, change one byte of the file, run `inspect`: nothing is written under `<data>/reports/`, no report is returned, and the file is listed in `unavailable` with `hash-mismatch`. A fixture port output and a fixture kept-in-place file that each have a second hard link (`fs::hard_link` inside the temporary directory) still produce a stored report. A planted report for an unapproved hash is replaced by the computed one. Controls: a symlink or reparse point at the path gives no report; a file over the cap (tests pass a small cap) gives `too-large` and nothing is stored |
| VA6 | TV2 | Lineage and diff, run through the real `install` and `prepare` commands and never through `inspect`: approving version 2 after version 1 shows exactly the added and removed capabilities. Version 2's archive has a different file name and its archive diff still fires. A capability that appears only in a member that is new, renamed or nested in version 2 is in the archive diff's `added`. A `partial` new version against a `full` baseline keeps `added`, empties `removed` and gives `not-fully-analysed`. A side with `analysis: none` gives `not-analysed`. An `analyzer` change gives `analyzer-changed`. A hash approved before lineage existed gets its entry on the next passing install or prepare. A declined approval appends nothing. A new port output path gives `no-baseline`. Control: a first approval gives `no-baseline`, not a list of added capabilities |
| VA7 | TV4 | `plan skycraft --json`, `port-status --json`, `prepare --json`, `status --json` and `inspect --json` carry the new members with the documented shape (keys and types; `prepare` report content differs by platform). Existing members are unchanged (golden). `plan bo2rust --json` is byte-identical to before (golden). `plan --json`, `status --json` and `port-status --json` leave the data folder untouched (the `assert_untouched` check) |
| VA8 | TV3 | Evidence never reports `scanned`, `source-matched` or `reviewed`; every check at its best value still gives `unverified`; no manifest field can set a level. A revoked hash gives `blocked` through `status --json` (deployed fixture, hash added to `blocklist.json`) and `port-status --json` (built fixture, output hash revoked). A Mach-O fixture gives the package outcome `not-analysed`; a PE control gives `ran`. An invalid blocklist file gives `unreadable`, never `not-listed`. Controls: `plan --json` with the same revoked hash exits non-zero with `REVOKED_HASH` and prints no `evidence`; a drifted game and a changed kept file give `level: unverified` |
| VA9 | TV5 | `blocklist add`, `remove`, `list`: bounds, confirmation; a blocked hash stops install and launch and leaves uninstall usable. A duplicate add, a reason with a control character, an add that would pass 1 MiB, and an add while the operation lock is held each leave the file byte-identical and loadable by the normal reader. After every successful add and remove the file loads and has link count 1 |
| VA10 | TV8 | Desktop: the report and diff render for both package kinds on the real backend path (a `status_view` test for BO2Rust), not the mock alone. The three members survive `status_view`; absent members keep the defaults; a report over the bound, a 17th report and a report whose key matches no output are each dropped. Untrusted strings are bounded (a DLL name with bidi and control characters). A synthetic Mach-O header, an import-free PE and a truncated PE each show their fixed sentence. Consent is disabled until a `full` report, or the fixed `partial`, `none` or no-report sentence, is shown. Control: with none of them consent stays disabled |
| VA11 | TV1 | Format: a thin Mach-O in both byte orders, a fat Mach-O with 2 architectures and an ELF give their format with `analysis: "none"`, `reason: "format-not-analysed"`. `CAFEBABE` followed by 44 is `macho`, by 45 is `class`. Empty input gives `empty`; random bytes give `unknown`. A PE with a JAR appended and offsets rewritten reports PE imports and JVM capabilities with `format: pe` and `archive-appended`. A PE followed by a bare empty ZIP end record still reports its imports. A PE with a JAR appended and offsets not rewritten gives `partial` and `archive-unreadable`. A 7z with a ZIP appended has the members of both analysed. Control: an ELF named `x.dll` is still `elf` |
| VA12 | TV1 | Containers: a 7z and a ZIP holding the same files give the same capabilities and member counts. Layers: in zip(1) > zip(2) > zip(3) > jar(4) the class inside the layer-4 JAR is analysed; with one more level the inner archive is not opened, counts in `skipped` and gives `nested-too-deep` and `partial`. Names: a class named `Aux.class`, `a.class` beside `A.class`, a member name holding ESC bytes, a member with a traversal path and an entry named `x/` that has data each carry a capability that is reported. Two members with the same name give `partial` and `duplicate-member-names`. One encrypted and one unsupported-method member count in `skipped` (`members-skipped`, `partial`) and the rest are analysed. With lowered `Limits`, a member or nested archive whose declared size exceeds the remaining budget is not decoded; `skipped` and `truncated` are set. Control: a clean archive has `skipped: 0`, no note and `full` |
| VA13 | TV1 | Each note has one fixture that sets it and one that does not; each `packer-section` name has a test; entropy fixtures stay far from the threshold (a repeated 0..=255 ramp is 8.0, one repeated byte is 0). Nine matching imports give `count: 9` and 8 sorted evidence entries. No entry exceeds 300 bytes with a 256-byte name inside a nested member path, and none is cut inside a `\xNN` escape |
| VA14 | TV2 | Store and lineage: a report over 1 MiB is not stored. A stored report with another `analyzer`, an unknown schema or a `sha256` that differs from its file name is not used. A corrupt file is treated as missing and replaced by the next write. The plan JSON digest, ledger and approval record are byte-identical with and without a report store. The 9th approval under a key drops the oldest. At 4,096 keys or 1 MiB the approval is still recorded and the lineage append is skipped with a warning on stderr. A corrupt or unwritable `lineage.json`, and a held `lineage.lock`, leave approval, install behaviour and the exit code unchanged |
| VA15 | TV4 | Human output golden: the state sentence appears before each `NATIVE APPROVAL:` line, for one artifact with capabilities, one `full` with none, one `partial` and one `none`. Control: no output holds a bare `can:` line |
| VA16 | TV1-TV5 | Real artifacts, read-only: no download, no game-folder write, no launch. (a) An `#[ignore]` test in the style of `tests/real_artifacts.rs` takes the path of the cached SkyCraft archive from an environment variable, checks SHA-256 `1133ecde384d70d5261cbc9ba149bc7b544e1653b78846a1623b56241bb392c3` first, fails (not skips) when the file is absent and never reads the real data directory implicitly. Expected (measured 2026-11-14): `analysis: full`, `truncated: false`, `members.total` 3,630, `pe` 37, `class` 2,556, `archives` 52, `skipped` 0, and no `nested-too-deep`, `archive-appended`, `archive-unreadable` or `managed-code-not-analysed` note. (b) The coordinator runs `inspect` on the built BO2Rust outputs and records format, `analysis`, member counts and capabilities in the backlog. An archive that is not cached is recorded as skipped. Emma reading the dialog is part of her existing visual review, not a new gate |
| VA17 | TV1-TV5, TV8, rule 1.5 | Fixed strings: the strings added by TV rows (capability texts, note texts, check names, outcomes, state sentences, diff texts, blocklist texts) live in one table per surface. A test checks, by whole word and ignoring case, that none contains `safe`, `clean`, `clear`, `verified`, `trusted`, `malware` or `virus`, or the phrase "no capabilities". Excluded: the level name `unverified`, the fixed "not a safety result" and "not a safety verdict" sentences, file-derived evidence strings and `blocklist --reason` text. Each fixed text has a test. Control: adding "clean" to a table fails the test |
| VA18 | TV4 | `fetch`: uncached without `--approve-download` returns `DOWNLOAD_APPROVAL_REQUIRED` and writes nothing; pre-cached exits 0 with no network; a revoked hash gives `REVOKED_HASH` before acquisition; a wrong digest gives `PLAN_CHANGED`; a `manual` artifact is untouched; `--yes` and `--approve-native` are not accepted and nothing is downloaded. With every native hash already approved and the archive not cached, the download step leaves the game tree, `<data>/ledgers`, `<data>/approvals` and `<data>/reports` unchanged and exits 0. The desktop `fetch` bridge command builds exactly the 2.7 arguments |
| ZA1 | Address policy table: every refused range and name form is refused, including a name that resolves to one public and one private address |
| ZA2 | HTTPS client: redirect, oversize headers, oversize body, slow body, chunked body, non-200 and a second resolution attempt are each refused or bounded |
| ZA3 | Pay request: every malformed field is refused with its code; `lud16` charset; `lud06` decode; a callback on a refused host is refused |
| ZA4 | Zap request: tags exactly as 3.5; private relays never appear; the bytes hashed are the bytes sent; remote signer path; anonymous key differs every time |
| ZA5 | Invoice: wrong amount, missing amount, wrong description hash, `d` instead of `h`, expired, wrong network, bad signature and oversize are each refused; a valid one passes |
| ZA6 | Receipt: wrong provider key, wrong invoice, altered description, wrong amount and a bad signature are ignored; the valid one is accepted once |
| ZA7 | Private-only mode and a read-only identity offer exactly the modes of 3.1 |
| ZA8 | Desktop backend: no key, secret or other recipient's data in any IPC body; the wallet sink refuses everything but a verified invoice; commands refuse without a session |
| ZA9 | Product rules still hold: a tip changes no friends, invites, order or trust; install and launch need no wallet; no provider is contacted before the dialog opens (connection count is zero) |
| ZT10 | Live, Emma: one small real tip to a friend by QR, and the receipt appears |

## 7. Lines this spec amends

Landed by the coordinator in the same commit as this file, before any lane starts.

AGENTS.md:

- "Current state": one paragraph naming Emma's 2026-11-14 request and this file, and
  her 2026-11-15 choice of the Rust libraries over the NDK for zaps.
- "Scope and specification", the Nostr bullet: zaps are no longer "out of scope"; they
  follow this file. DMs, NIP-05 verification and avatars stay out.
- "Risk and execution bounds", work mode: zap tips are `high_risk`.
- "Manifest and admission": zap-tip network requests are made only where section 3
  says, never by core, the CLI, manifests or deploy; `tipRecipients` are also the
  recipients of a package tip, and a real key is added only from the creator's official
  source with Emma's approval; the "No payment, wallet, vault, NWC, LNURL,
  antivirus/capability scan or online revocation" line becomes "nosblox never pays an
  invoice and holds no funds or wallet secret", with static capability reports and zap
  requests for tips paid from the player's own wallet as the stated exception.
- "Approval gates": gate 5, "Contacting a real Lightning provider, opening a real
  invoice in a wallet, or any real payment: Emma only."
- Every other line stays, in particular the manifest rules, the transaction rules and
  gates 1 to 4.

Other files:

- docs/adr/0006-payment-and-trust-boundaries.md: a dated amendment note; its rules
  stay.
- schemas/package.schema.json, `tipRecipient.pubkey` description: also the recipient of
  a package tip.
- README.md and apps/desktop/README.md are reworded by the lane that lands the code
  that makes a sentence false, not earlier.

## 8. Open for Emma

- Whether the local zap history should keep the recipient for anonymous and private
  tips (3.8 keeps it).
