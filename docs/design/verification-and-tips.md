# Mod verification and zap tips

Status: the first slice of both features is built, 2026-11-15 (coordinator). Emma's
request, 2026-11-14: "focus on improving and implementing the Nosblox mods
validation/verification and zaps tipping features." This text states what the code
does. It needs no other file to be read with it.

- **Built, verification.** The analyser (TV1), the report store, lineage and diff
  (TV2), evidence and level (TV3), the new CLI members and the `inspect` and `fetch`
  commands (TV4), the `blocklist` commands (TV5) and the desktop surface (TV8). Of the
  rows of 2.8, TV6 and TV7 are built (2026-11-28), TV10 and TV11 have their local
  slice (2.11), TV9 needs Emma and TV13 is not built (status 2026-11-28; the
  backlog rows hold the evidence).
- **Built, signature facts, 2026-11-19 (2.1.1).** TV12 (Authenticode, Windows only)
  and hub row HX16 (a signature header on the pinned commit of a port): the core
  module `signature.rs`, `inspect` text and JSON, the source fact that `prepare`
  records, and ADR 0015. Fixture-tested on Windows only (VA19, VA20). Since
  2026-11-28 the port page shows the source signature sentences (2.1.1, tested on the
  Mac and PC 1); Authenticode facts are still shown by `inspect` only.
- **Built, zap tips.** Rows ZT1 to ZT8 and ZT11: a tip paid from the player's own
  wallet, to a friend or to a package's recipients. The zap client is written in Rust
  in `nosblox-social`, with the `lightning-invoice` and `qrcode` crates (Emma,
  2026-11-15: "Yes, download", and after a comparison with the NDK, "Yes, use Rust";
  3.14 and ADR 0012). Everything 3.1 lists under "Not built" is not built.
- **Tested, on Windows only (2026-11-15).** One independent review of each area
  followed the build, and its corrections are in the code this text describes. The
  coordinator's full run on the corrected code passed: the root workspace (1,128
  tests, 12 ignored), the desktop backend (144 tests, 1 ignored; it ran after the root
  build, so it used the corrected CLI) and the frontend (1,073 tests), with clippy,
  formatting, typecheck, lint and build. The run before the review had 1,097, 143 and
  1,069.
- **Not tested.**
  - macOS: neither feature has been compiled or run there.
  - Any real Lightning provider, and any real invoice or payment (row ZT10; Emma only,
    approval gate 5). A TLS handshake against the bundled web roots has never run.
  - A `fetch` that downloads (approval gate 1). Only its refusals and the
    already-cached path ran.
  - `inspect` on built BO2Rust outputs (VA16 b): this PC holds no build of the pinned
    revision. The real SkyCraft archive (VA16 a) was read once and gave the expected
    report, and the cached SKSE archive was read once through the changed 7z guard
    (129 members; an `#[ignore]` test in core `tests/components.rs`). No install ran
    with the corrected reader.
  - The UI in a running window: the dialogs are checked by markup tests only, and no
    command was called over real IPC.
  - Public and anonymous zaps through the desktop backend (they are tested in
    `nosblox-social` only), and the wallet handoff with a real invoice.
- **Regtest lab, 2026-11-16 (3.15).** Built: a private Lightning test network on this
  PC (Bitcoin Core and two LND nodes in Docker, one channel), a lab provider, scripts,
  and a lab build of the app (cargo feature `zap-lab`, off by default). Tested on
  Windows: root workspace 1,152 tests (13 ignored); `nosblox-social` with `--features zap-lab` 589 (1 ignored); desktop backend 155 (1 ignored) and 151 with the feature (1 ignored); frontend 1,088; clippy for both builds, formatting, typecheck, lint and build all clean. One real regtest tip of 21 sats ran end to end without the window
  (`check.ps1 -Sats 21`): the pay request, a real invoice that passed 3.6, a real
  payment from the payer node and a signed receipt that passed 3.7. Not tested: the
  same tip through the app window; macOS (the lab is Windows only); a third-party
  provider; mainnet (ZT10 stays open).
- Section 6 marks every acceptance row as tested, not tested or not built, and names
  what was added with the review corrections. Section 8 lists what waits for Emma.

## 0. Where the code stood before this work (2026-11-14)

The state of the code before the first slice was built, for reference:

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
- The in-memory archive readers in `components.rs` (`read_archive_bytes`, `read_zip`,
  `read_seven_zip`) are private; the public `read_archive` takes a path. All fail the
  whole archive on the first bad entry. `cache::read_local` refuses a file with more
  than one link, and cargo hard-links every build output.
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
   folder (or a temporary `SocialConfig.data_dir`). No agent runs any nosblox command
   against the default data folder or a real game folder. Fixtures are synthetic bytes
   built in the test, hosts under `.test`, and keys generated in the test or taken from
   published specification test vectors (BOLT 11, NIP and LUD examples), plus the
   synthetic TLS test keys of ZA2b. No report made from a real artifact, no invoice
   from a real provider and no real person's Lightning address is committed. The
   NIP-57 `lnurl` example is kept only as its opaque bech32 string: the address it
   decodes to is written in no file of `crates/nosblox-social`, and a test scans the
   crate for it. In desktop backend tests the bridge refuses to start the repository's
   CLI build (a binary in `target/debug`) unless a fixture Steam root and a data
   folder are both set (`TEST_FIXTURE_REQUIRED`, test builds only), so a backend test
   cannot reach this PC's Steam library or the default data folder through the real
   CLI.

## 2. Verification

### 2.1 Capability report (TV1)

A new portable module in `nosblox-core`, `inspect`, reads the exact bytes of an
artifact and reports what the code is able to do. It never executes, loads, extracts to
disk or shells out. It does no file IO: callers pass bytes (2.2). It has no dependency
beyond those the crate already has. Section 5 lists the files.

Entry point:

```rust
pub fn analyze(name: &str, bytes: &[u8]) -> Report;          // never fails, never panics
pub fn analyze_with(name: &str, bytes: &[u8], limits: &Limits) -> Report;
```

`analyze(name, bytes)` is `analyze_with(name, bytes, &Limits::default())`. `name` is
only a label for the caller's messages: it never enters the report and never selects a
parser. The analyser computes `sha256` and `size` from `bytes`.

`Limits` holds the bounds that tests lower: the layer limit, the entries, bytes and
member size of one archive, the two cross-layer budgets, the PE section, DLL and
function caps, the name cut and the name scan length, the evidence count and length,
and the smallest section whose entropy is measured. Its defaults are the values of this
section. The 7z header, block and dictionary bounds are the constants of
`components.rs`, and the entropy threshold is a constant; `Limits` does not hold them.

A parse problem is a finding inside the report (`analysis: "partial"` or `"none"` with
a `reason` code), never an error and never a reason to refuse an install by itself.

**Format.** `format` is decided by content, never by file name. The rows are tested in
table order:

| Format | Detected by | Slice 1 |
|---|---|---|
| `pe` | `MZ`, `e_lfanew`, `PE\0\0`, from the start of the file | imports analysed (PE32 and PE32+) |
| `class` | `CAFEBABE` and a class-file major version of 45 or more | constant pool analysed |
| `macho` | `FEEDFACE`/`FEEDFACF` either byte order; `CAFEBABE` that is not a class file (fewer than 45 architectures are read, 45 or more give `none`/`bounds`); `CAFEBABF` (fat64, recognised, not analysed) | load commands and imports analysed for executables, libraries and bundles (2.1.2, TV7); other Mach-O file types recognised, not analysed |
| `elf` | `\x7fELF` | recognised, not analysed (`reason: "format-not-analysed"`) |
| `sevenz` | 7z signature | members analysed, nested archives followed |
| `zip` (includes JAR) | no start signature above, and a ZIP end record | members analysed, nested archives followed |
| `unknown` | anything else | `analysis: "none"`, `reason: "format-not-analysed"`; empty input gives `reason: "empty"`; a ZIP with bytes after its end record gives `reason: "malformed"` (below) |

A ZIP end record means the last signature `PK\x05\x06` in the final 65,557 bytes whose
comment length ends exactly at the end of the file. A bare scan for the signature is
not enough.

A ZIP or JAR that has other bytes after its end record fails that test. Other readers
may still open such a file (not measured here), so it must not pass as a plain file
that holds no archive. nosblox recognises it when no end record passes the test above
and a signature `PK\x05\x06` in the final 65,557 bytes has a directory-size field that
leads back to a central-directory record (`PK\x01\x02`). Such a file is never opened.
It is reported as holding an archive that could not be read: the note
`archive-unreadable` is added with the reason `malformed`, `members` is present with
every count 0, and `format` stays what the table gives. A file with no start format is
therefore `format: unknown`, `analysis: none`, `reason: malformed`. A PE with such a
tail stays `pe`, keeps its imports and is `partial`/`malformed`. A member in this state
is counted in `skipped`. An end record that does not start in the final 65,557 bytes
is not looked for.

Every file and every member is also tested for a ZIP end record, whatever its
`format`:

- When a file whose `format` is not `zip` has one, the ZIP is opened too. Its members
  are analysed and counted in `members`, the note `archive-appended` is added, and
  `format` keeps the start format. The file's own analysis (PE imports, class constant
  pool, 7z members) still runs.
- When an end record is present but the archive cannot be opened, the note
  `archive-unreadable` is added and `analysis` is at most `partial`, with the reason
  the archive was refused for (`malformed`, or `bounds` for the entry limit). A member
  in this state is also counted in `skipped`. The same note is set for a 7z that cannot
  be opened.
- A member that is both a start format and a ZIP is counted once under its start format
  and once under `archives`.

**PE.** Read the import directory (data directory 1) and the delay-load import
directory (data directory 13) through the section table. No export directory is read
(row TV13). Record each imported DLL (lower-cased ASCII) and function name; an import
by ordinal is recorded as `<dll>#<ordinal>`, the ordinal in decimal. Record machine,
`exe` or `dll`, and whether a certificate table is present (data directory 4: "a
signature block is present; nosblox does not check it").

- Header fields. `machine` is `x64` for 0x8664, `x86` for 0x014c, `arm64` for 0xaa64,
  else `other`. `kind` is `dll` when `IMAGE_FILE_DLL` (0x2000) is set in the COFF
  characteristics, else `exe`. A data directory is present when its index is below
  `NumberOfRvaAndSizes` and its address field is not 0.
- Once `format` is `pe`, a COFF header, an optional header (magic not 0x10b or 0x20b,
  or too short for the directories it declares) or a section table that cannot be read
  gives `analysis: none`, `reason: malformed` and `pe: null`. Any later failure is
  `partial` with `pe` filled.
- All RVA, size and offset maths is checked u64 arithmetic and every read uses `get`.
  A wrap or a range outside the file ends that walk as `partial`/`malformed`; what was
  read before is kept.
- An RVA maps through the first section, in table order, with
  `VirtualAddress <= rva < VirtualAddress + SizeOfRawData`. A section with no raw data
  holds no RVA. A directory or name RVA that maps to no section is
  `partial`/`malformed`.
- A section layout that a loader may map differently from the rule above is never
  `full`. The report is `partial`/`malformed` when a section with raw data has
  `VirtualAddress + SizeOfRawData` greater than the `VirtualAddress` of a section at a
  higher address, or a `PointerToRawData` that is not a multiple of 512. Imports are
  still read by the rule above and still reported. nosblox does not model the Windows
  loader (how Windows maps such a file is not measured here): it only declines to call
  the file `full`, because the imports it read may not be the ones that load.
- Names are read through the import lookup table (`OriginalFirstThunk`); when that
  field is 0, through `FirstThunk`. Thunks are 4 bytes for PE32 and 8 for PE32+; the
  top bit marks an import by ordinal (the low 16 bits).
- Delay-load descriptor fields are RVAs when attribute bit 0 is set. A descriptor
  without that bit holds addresses and ends that walk as
  `partial`/`format-not-analysed`. A delay-load descriptor with no name table is
  `partial`/`malformed`.
- A name's terminator is searched for at most 4,096 bytes; none within that ends the
  walk as `partial`/`malformed`. A name longer than 256 bytes is cut to 256 bytes,
  matched on those bytes (every table entry is shorter) and the walk continues;
  `analysis` stays `full`.
- `imported_dlls` is the number of descriptors read from the import directory and the
  delay-load directory together (a DLL named twice counts twice). `imported_functions`
  is the number of thunk entries read from both, by name or by ordinal. The caps of
  512 and 16,384 apply to these two totals. A cap ends the walk as `partial`/`bounds`;
  imports read before the cap are kept.
- With more than 96 sections only the first 96 are used, the import walks still run,
  and the report is `partial`/`bounds`.
- A non-zero data directory 14 (CLR header) gives `partial`/`format-not-analysed` and
  the note `managed-code-not-analysed`. Native imports are still reported. The .NET
  analysis of architecture 4.11 is not built in this slice.
- `no-imports` is set only when both walks ended normally with no thunk entry.
- `high-entropy-section`: a section with `IMAGE_SCN_MEM_EXECUTE` set and at least
  4,096 bytes of raw data in the file, whose Shannon entropy over byte values is at
  least 7.2 bits per byte (a nosblox threshold). Each byte of the file is measured at
  most once; executable sections that overlap beyond that give `partial`/`bounds`.
- `packer-section`: a section name, with trailing NULs removed, that equals exactly
  (case-sensitive) one entry of a closed list kept in the PE table file: `UPX0`,
  `UPX1`, `UPX2`, `.aspack`, `.themida`, `.vmp0`, `.vmp1`, `.MPRESS1`, `.MPRESS2`,
  `.petite`. This list is not pinned from a source and has not been checked against
  one.

**Class files and JARs.** Parse the constant pool only (bounded: at most 65,535
entries, declared by the format). Collect class references and method references
(class name plus method name). Bytes after the constant pool are not read.

- Pool entries are numbered 1 to count-1. Sizes by tag (JVMS 4.4; no copy is pinned in
  this repository and the sizes have not been checked against the published table):
  1 = u2 length plus that many bytes; 3, 4 = 4 bytes; 5, 6 = 8 bytes and take two
  slots; 7, 8, 16, 19, 20 = 2 bytes; 9, 10, 11, 12, 17, 18 = 4 bytes; 15 = 3 bytes.
- An unknown tag, an entry or length past the end of the file, a Long or Double with
  no room for its second slot, or a pool count of 0 ends the sizing as
  `partial`/`malformed`, keeping what was read.
- Class references are the names of all tag 7 entries. Method references are tags 10
  and 11, resolved only as Methodref -> Class -> Utf8 and Methodref -> NameAndType ->
  Utf8, with the tag checked at each step. Nothing else is followed: String,
  Fieldref, MethodHandle, Dynamic and the other entries are only sized.
- On a followed path, an index that is 0, past the pool or the second slot of a Long
  or Double, or a target with the wrong tag, drops that reference and makes the report
  `partial`/`malformed`. The other pool entries are still read.
- Class and method names are cut to 256 bytes, like PE names.

**Containers.** `inspect` walks ZIP, JAR and 7z archives itself, in memory, member by
member, with the numeric bounds of the guarded reader (`MAX_ENTRIES` 16,384 entries,
`MAX_TOTAL_BYTES` 512 MiB per archive, `MAX_FILE_BYTES` 128 MiB per member). It shares
those constants and `guard_seven_header` and `guard_coder` (made `pub(crate)`). It has
its own decoder and does not use `bounded_decode`. It does not call `read_archive`,
`read_archive_bytes`, `read_zip`, `read_seven_zip`, `Admission` or
`guard_zip_directory`: they return every member decoded, fail the whole archive on the
first bad entry and apply path checks.

- Layers. The bytes passed to `analyze` are layer 1. Archives at layers 1 to 4 are
  opened and their members analysed. An archive found inside a layer-4 archive is
  recognised by signature or end record only and is not opened: it counts as `skipped`
  and adds the note `nested-too-deep`.
- Names are labels. Members are analysed by content and never selected by name.
  `inspect` applies no path check (`validate_rel`, device names, case or prefix
  collisions, link attributes). A directory is a ZIP entry whose name ends in `/` and
  whose declared size is 0, or a 7z entry marked as a directory; it is not a member
  and is in no count. Every other entry is a file member, including a 0-byte file, and
  an entry with data is analysed whatever its name.
- A member is skipped (counted in `skipped`) when it is encrypted, its compression
  method is not supported by this build (the `zip` dependency decodes stored and
  deflate only), its local header cannot be read, its size is over 128 MiB (for a ZIP
  member, the larger of its declared size and its compressed size), it does not decode
  to exactly its declared size, it fails its checksum, a duplicate name hides it, or
  the per-archive 512 MiB total or a cross-layer budget is spent. A
  member that holds an archive which was not opened (nested too deep, over a limit or
  unreadable) is counted in `skipped` too. The rest of the archive is still analysed.
  The note `members-skipped` is set whenever `skipped` is above 0, whatever the cause.
- An archive is not opened when it has more than 16,384 entries, when a 7z header,
  block or dictionary limit is broken, or when its directory is encrypted, multi-disk
  or malformed. Three more cases count as `malformed` and are set out below: a ZIP
  record with a ZIP64 block the `zip` crate reads differently from other readers, a
  ZIP whose directory the crate cannot parse within its read allowance, and a 7z coder
  that declares 0 input or 0 output streams. At layer 1 the report is then
  `analysis: "none"` with `reason: "bounds"` or `"malformed"`. When nested, the parent
  counts it in `skipped`.
- ZIP directory. A walk counts the central-directory records. It starts from the end
  record found by the test above, requires the directory's offset plus its size to
  equal that record's position (the ZIP64 record's position when ZIP64 is used), and
  checks each record's signature and that its name, extra field and comment stay
  inside the directory. General-purpose bit 13 on any record means the directory is
  encrypted. Bit 0, bit 6 or method 99 marks that one member as encrypted. If the walk
  fails, the archive is not opened.
- ZIP64 blocks. The walk also refuses a record that the `zip` crate reads differently
  from other readers. The crate takes both sizes and the header offset from a ZIP64
  extra block (id 0x0001) of 24 data bytes or more, whatever the 32-bit fields hold,
  and from the last such block. So the archive is not opened (`malformed`) when a
  central-directory record holds more than one ZIP64 block, or holds one of 24 data
  bytes or more while its 32-bit compressed size, uncompressed size or header offset
  is not `0xFFFFFFFF`. The values are not compared: a block that repeats the real
  32-bit fields is refused too. Go's ZIP writer is reported to write that shape for an
  entry of 4 GiB or more (not measured here); such an archive is not opened.
- ZIP members. The `zip` crate is opened at offset 0 with a known archive offset
  (`ZipArchive::with_config`), never with `ZipArchive::new`, which accepts an archive
  whose offsets do not match the file. The crate still searches the file for an end
  record by its own looser rule, and after a directory it refuses it goes back to each
  earlier end record in turn. So it reads through a byte allowance: at most twice the
  bytes from the directory start to the end of the file, plus 128 KiB. Past that the
  archive is not opened (`malformed`). The allowance is lifted once the crate's
  archive is the one the walk counted. A crate error, another offset or directory
  start than the walk's, or more members than the walk counted, means the archive is
  not opened; this includes a record the crate refuses, such as method 99 without its
  AE-x extra field. Fewer members than the walk counted means members share a name and
  the crate has collapsed them: the note `duplicate-member-names` is added, and the
  hidden records count in `total` and `skipped`.
- 7z. `guard_seven_header` runs first; any error from it means the archive is not
  opened (`bounds` for a limit, `malformed` for anything else). That includes an
  archive with an AES-coded block, and a coder that declares 0 input or 0 output
  streams. The guarded reader of `components.rs` runs the same guard, so on the
  install path `read_archive` returns `INVALID_ARCHIVE` for such a coder. After the
  guard passes, blocks are decoded one at a time. A block whose coder this
  build cannot decode, or that fails while decoding, is abandoned: the member that
  failed and every later member of that block count as `skipped`. A member over the
  128 MiB size ends its block the same way.
- Budgets across all layers: 65,536 members and 1 GiB of decoded bytes. Before a ZIP
  member is decoded, the larger of its declared size and its compressed size is
  checked against the 128 MiB member bound, the 512 MiB archive total and the
  remaining byte budget, and that larger number is what is charged. Before a 7z block
  is decoded, the block's whole unpack size is checked and charged the same way. A
  member or block
  that does not fit the cross-layer budget is not decoded: its members count as
  `skipped` and `truncated: true` is set. Once the member budget is spent, the
  remaining members of the current archive count as `skipped` and no further archive
  is opened. Charged bytes stay charged. The decoded bytes of one member are dropped
  before the next sibling is read.
- A container is `full` only when no member was skipped, no budget was hit, no archive
  was nested too deep or unreadable, no name was duplicated, and every member
  recognised as `pe`, `class`, `macho` or `elf` is itself `full`. Otherwise it is
  `partial`, never `full`. Members of `unknown` format do not lower it.
- Reason of a `partial` container. It is `bounds` whenever a member was skipped, for
  any cause, a budget was hit, an archive was nested too deep or names were
  duplicated. No per-cause reason table is built: an encrypted member, a failed
  checksum and a spent budget all give `bounds`. When a container is `partial` only
  because a member is not `full`, it takes that member's reason, by the order in the
  Report rules.
- Nothing is written to disk.

**Capabilities.** A closed set of eight ids. The mapping tables live in one file each
for PE and JVM (`inspect_pe.rs`, `inspect_jvm.rs`, section 5), and every accepted name
has a test.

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

**Notes.** A second closed set of 15 ids, shown as limits of the analysis, not as
capabilities. The CLI and the desktop show the same fixed text for each:

| Id | Set when | Shown as |
|---|---|---|
| `loads-libraries-at-runtime` | a PE imports a name of that expansion | "loads libraries while running, so the import list is not the whole picture" |
| `delay-imports` | a PE has a delay-load import directory | "loads some imports only when first used" |
| `ordinal-imports` | a PE imports by ordinal | "imports some functions by number, which nosblox cannot name" |
| `no-imports` | both PE import walks ended normally with no entry | "lists no imports, which does not show what it can do" |
| `high-entropy-section` | the PE rule above | "has code that looks compressed or encrypted" |
| `packer-section` | the PE rule above | "has a section name that packers use" |
| `signature-block-present` | a PE has a certificate table; the analyser does not check it (`inspect` shows a separate Authenticode fact, 2.1.1; the note and its text are unchanged) | "has a signature block, which nosblox does not check" |
| `managed-code-not-analysed` | a PE has a CLR header | "holds .NET code, which nosblox does not read yet" |
| `uses-reflection` | JVM: any class reference under `java/lang/reflect/`, a method reference to `java/lang/Class.forName` or `java/lang/ClassLoader.loadClass`, or a method reference on `java/lang/invoke/MethodHandles$Lookup` whose method name starts with `find` (the one prefix rule on a method name). This is the slice 1 form of architecture 4.11's "heavy reflection"; obfuscation detection is not built. | "uses reflection, so the reference list is not the whole picture" |
| `members-skipped` | `members.skipped` is above 0 | "some files inside could not be read" |
| `nested-too-deep` | an archive below layer 4 was not opened | "an archive nested too deep was not opened" |
| `duplicate-member-names` | ZIP members share a name | "files inside share a name and not all were read" |
| `archive-appended` | a file of another format also holds a ZIP that was opened | "another archive is attached to this file and was read too" |
| `archive-unreadable` | a ZIP end record (exact, or with bytes after it) or a 7z was found and the archive was not opened | "an attached or nested archive could not be read" |
| `truncated` | the member budget or the byte budget across layers left something unread | "nosblox stopped at its size limit" |

No caller edits a report. The manifest's runtime-download declaration is not a note:
the desktop reads it from the manifest (2.7), and the CLI prints one fixed line before
the first state sentence when it is true (2.5).

These are signals for the player and for reviewers. SkyCraft legitimately uses the
network. The report never ranks, scores or gives a verdict.

**Strings from files.** Every string taken from a file (member path, DLL, function,
class, method) is matched against the tables raw, then escaped before it enters the
report: each byte outside 0x20-0x7E, and the backslash, becomes `\xNN` with two
lower-case hex digits. Such strings are display data only: they are never used as a
path, a command or a URL. The CLI prints report strings only in this escaped form.

A member path is, for ZIP, the raw central-directory name bytes as the `zip` crate
returns them (`name_raw()`); for 7z, the UTF-8 bytes of the name the crate returns.
Each path is escaped on its own. An entry found at depth is prefixed with every
enclosing member path, outermost first, each followed by ` > `, for example
`SkyCraft-Minecraft.zip > mods/a.jar > com/x/Y.class > java/net/Socket`. A path is cut
near 300 escaped bytes before entries are sorted, so very long paths that agree on
those bytes give one entry.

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
    { "id": "network", "count": 2, "evidence": ["winhttp.dll!WinHttpOpen", "ws2_32.dll!connect"] }
  ],
  "notes": ["loads-libraries-at-runtime"],
  "members": null
}
```

- `analysis`: `full`, `partial` or `none`. `reason` is a fixed code when it is not
  `full`: `format-not-analysed`, `malformed`, `bounds`, `too-large`, `empty`. When
  several apply, to a file or through a container's members, the first of `bounds`,
  `malformed`, `format-not-analysed` wins. `empty` is only the reason of empty input.
  `too-large` is never produced by `analyze`: only the caller's report of a file over
  its size cap carries it (2.2).
- A file with members has one flat report. `capabilities` is the union over the file
  itself and every analysed member, and `notes` is the union of their notes, without
  paths. `pe` describes only the file itself and is null unless its `format` is `pe`
  and its headers could be read.
- `evidence` is the list of distinct escaped entries of that capability:
  `<dll>!<function>` or `<dll>#<ordinal>` for PE, `<class>.<method>` or `<class>` for
  JVM, prefixed with the member paths when it comes from inside a container. The
  entries are sorted by the byte values of the whole entry, prefix included. The first
  8 are kept, and each is then cut to at most 300 bytes at an escape boundary, with no
  marker added.
- `count` is the number of distinct entries, counted per file and summed, before the
  cap of 8 and before the cut. Two members with the same path (possible in a 7z, or
  with an appended ZIP) are counted separately.
- `members` is an object whenever a ZIP end record (exact, or with bytes after it) or
  the 7z signature was found in the file, else null:
  `{ "total", "analysed", "pe", "class", "archives", "skipped", "truncated" }`. Every
  field covers all layers below the file.
  - `total`: file members listed by the directory of each opened archive, inner
    archive files and records hidden by a duplicate name included. The members of an
    archive that was not opened are counted nowhere.
  - `skipped`: members that were not decoded, plus members that hold an archive which
    was not opened.
  - `analysed`: `total` minus `skipped`.
  - `pe`, `class`: decoded members of that format. A member whose own code was read
    but whose attached archive could not be opened counts here and in `skipped`, so
    `pe` plus `class` can exceed `analysed`.
  - `archives`: decoded members in which an archive was found and opened.
  - `truncated`: true exactly when the note `truncated` is set. "A report is
    truncated" in 2.3 and 2.4 means this field.
- `capabilities` and `notes` are sorted by id. The same bytes always give the same
  report.
- `analyzer` is bumped whenever a table or parser change can alter a report. It is 2
  since TV7 (Mach-O analysis and the `macho`, `elf` member counts). It was 1 from
  2026-11-15. A stored report with `analyzer: 1` is not used in place of a computed
  report (the file counts as having no report; `capability-report` is `not-available`
  until a writer recomputes it) and as a diff baseline gives `analyzer-changed` with
  empty lists.

### 2.1.1 Signature facts (TV12, HX16)

Built 2026-11-19; ADR 0015 is the record. A signature fact names a check and its
result. It is never a verdict and never part of a `Report`: an Authenticode answer
depends on this PC's certificate store and clock, so it is not a function of the bytes
alone, and "the same bytes always give the same report" (2.1) stays true. The module
is `crates/nosblox-core/src/signature.rs`.

**What a fact never does.** It never changes `evidence` (2.4: the nine checks and the
level are unchanged, so a fact cannot raise a level), never replaces the player's
per-hash approval, never skips the blocklist, never blocks an install or a launch by
itself and is never shown as "trusted" or "safe". A `signed-invalid` result is shown
plainly and does not block: many legitimate mods are unsigned or self-signed, and an
offline chain failure is not proof of tampering (ADR 0015).

**Who computes it.** Only `inspect` (`Options::signatures`, off by default). `plan`,
`status`, `port-status`, `install`, `prepare` and `launch` compute no Authenticode fact,
and their output is unchanged.

**Authenticode (TV12).** One fact per file of the report set that has a report:

| `result` | When | Text after `signature: ` |
|---|---|---|
| `signed-valid` | `WinVerifyTrust` returned 0 for the file's embedded signature | "Windows accepted the embedded Authenticode signature, checked offline. Signed by <signer>[, certificate issued by <issuer>][, timestamp unix:<s>]. Revocation was not checked. A signature says who signed the file, not what it does." |
| `signed-invalid` | any other trust (`0x800bxxxx`) or crypto (`0x8009xxxx`) answer, with `status` (`0x` and 8 hex digits), for example `0x80096010` (bad digest) or `0x800b0109` (no root on this PC) | "Has an embedded Authenticode signature that Windows did not accept, checked offline (<status>). Revocation was not checked." |
| `no-embedded-signature` | `TRUST_E_NOSIGNATURE` (`0x800b0100`). A file signed only through a Windows catalog gives this too: catalogs are not looked up | "No embedded signature. Windows catalog signatures are not checked." |
| `not-checked` | `reason` says why: `not-pe` (the report's format is not `pe`), `inside-archive` (bytes decoded from an archive in memory), `too-large` (over the cap of 2.2), `other-platform` (not Windows), `error` (the file could not be opened again, no longer had the recorded hash, or Windows could not run the check: `0x800b0001` to `0x800b0003`, `0x80096001`, `0x80092003` and every answer outside the trust `0x800bxxxx` and crypto `0x8009xxxx` ranges, `0x8007xxxx` among them, with `status`) | "Not checked: <reason text>." |

- Which files are asked about. Only a `pe` file read from disk: a kept-in-place file
  (the game folder), a port build output (the runtime folder) and a cached source
  archive (`<data>/cache/<sha256>`, which is a ZIP or 7z today, so `not-pe`). A written
  file's bytes come from its archive member, so it is `inside-archive`, also when it is
  already deployed; checking the deployed copy on disk is not built.
- Binding to the hashed bytes. The file is opened again without following links
  (`util::safe_join`, `reject_link`, the reparse-point flag), with share mode read only
  so no writer can change it while it is open. Its bytes are read through that handle
  (cap of 2.2) and must have the recorded SHA-256; the same handle, moved back to the
  start, is the `hFile` that `WinVerifyTrust` reads.
- No network. Every call passes `WTD_UI_NONE`, `WTD_REVOKE_NONE`, `WTD_CHOICE_FILE`
  (one file's embedded signature; no catalog), `WTD_STATEACTION_VERIFY` and
  `dwProvFlags = WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_REVOCATION_CHECK_NONE`, and closes
  the state with `WTD_STATEACTION_CLOSE` on every path. A test reads these values back
  from the structure the code builds. No traffic capture was made (ADR 0015).
- Signer and issuer: the leaf certificate's simple display names
  (`CertGetNameStringW`), read for `signed-valid` only. A refused signature never shows
  a name: anyone can write any name into a certificate. Names are untrusted text: a
  name over 16,384 UTF-16 units is not read, and a name is escaped as report strings
  are (2.1) and cut to 256 escaped bytes at an escape boundary. It is display data
  only, never a path, a key or a command.
- `timestamp`: `unix:<seconds>`, the time Windows checked the signature as of
  (`sftVerifyAsOf` of the signer), given only when the signature has a timestamp
  countersignature. Measured once on this PC: for `ntoskrnl.exe` it was 2026-11-08,
  before the file's write time (2026-11-10) and not the time of the check.
- Only the primary signature is asked about.

JSON of one fact (all members always present):

```json
{ "schema_version": 1, "sha256": "<64 hex>", "check": "authenticode",
  "result": "signed-valid", "reason": null, "status": null,
  "signer": "Microsoft Windows", "issuer": "Microsoft Windows Production PCA ...",
  "timestamp": "unix:1794179965", "revocation": "not-checked", "catalog": "not-checked" }
```

`reason` is set exactly when `result` is `not-checked`; `status` always for
`signed-invalid`, only with `reason: error` for `not-checked`, else null; `signer`,
`issuer` and `timestamp` only for `signed-valid`.

**Source signature (HX16).** For a port nosblox builds from a pinned commit:

- `prepare` reads the commit object with `git cat-file commit <rev>` from the
  player's checkout (`runtime::read_commit_object`): the same git isolation as the
  build (`GIT_CONFIG_NOSYSTEM`, no prompt, no optional locks, a ceiling directory) plus
  `GIT_NO_LAZY_FETCH=1`, standard output only, at most 1 MiB, 120 s. No gpg, ssh-keygen
  or key store is called and no key is imported. It runs on both paths of `prepare`
  (built now, or already built) after the source check, and before the approval step.
- Only header lines before the first empty line are read. A `gpgsig` or
  `gpgsig-sha256` header gives `commit: present-not-checked` with `format` from the
  armour line (`openpgp`, `ssh`, `x509` or `unknown`). No such header gives `none`. A
  `gpgsig` written in the message, or in a continuation line, is not a signature. No
  object, an object that does not start with `tree `, a rev that is not 40 hex or an
  object over 1 MiB gives `not-read`.
- Checked against a key: never. There is no `verified` (or "checked") value: the
  manifest pins no signing key from an official source, so that state cannot be
  reached, and a stored file that claims it is refused. `key` is always `none-pinned`.
- Tags (HX16, built 2026-11-28, fixture-tested; VA45). A `local-dev` source port may
  name an optional `port.runtime.tag`, a local Git tag:
  - The name is at most 255 ASCII bytes, starts with `refs/tags/`, and uses
    slash-separated non-empty components of letters, digits, `.`, `_` or `-`.
  - A component may not start or end with `.` or end with `.lock`. `..` and
    UNRESOLVED are refused, and so are spaces, control characters, revision
    expressions and unknown fields. This holds in both manifest schemas, with their
    other rules unchanged.
  - The real BO2Rust manifest names no tag, because upstream has no tag for its pin.
  - `prepare` reads the tag from local Git objects only. Every lookup uses the same
    Git isolation as the commit read, plus `GIT_NO_LAZY_FETCH=1`.
  - The peeled object must equal `runtime.rev` exactly. Otherwise `prepare` refuses
    with `TAG_REV_MISMATCH` before any build or approval, on the cached-runtime path
    too.
  - The tag object is read with `git cat-file tag <name>`, capped at 1 MiB and 120 s.
  - Tag states:
    - a lightweight tag (no tag object) or an unsigned annotated tag: `none`;
    - signature armour in an annotated tag's message: `present-not-checked`, with
      `tag_format` `openpgp`, `ssh`, `x509` or `other`;
    - a missing or unreadable tag: `not-read`;
    - no tag in the manifest: `not-named`.
  - `source-signature.json` keeps `schema_version` 1. Beside the commit fact it
    records an optional `tag_name`, required for every named-tag state, and a
    `tag_format`, present exactly for `present-not-checked`.
  - `key` stays `none-pinned`. No value says checked or verified.
  - VA20's size, schema, unknown-field and consistency refusals apply to these
    members. `inspect` also refuses a stored fact that names another manifest tag.
  - JSON and human `inspect` show the fact. `port-status --json` carries it as
    `sourceSignature` (the stored fact or null) and `sourceSignatureLines`, the same
    plain sentences `inspect` prints (2026-11-28).
  - The desktop shows those sentences, and only those, as "Signature" details of the
    "Built from pinned commit" fact. The backend copies at most two lines, each
    printable ASCII and at most 300 bytes. A bad line is dropped on its own; a list
    of three or more, or a value that is not a list, gives none. The page applies the
    same list rule and bounds each line again as untrusted text (300 characters). A
    sentence naming a non-ASCII tag is dropped, not shown. The fact object never
    reaches the window.
  - No evidence level, consent rule or blocklist rule changes.
  - Not built: checking a signature against a pinned key.
- A failure is one `warning:` line on stderr and records `not-read` when it can; it
  never changes the result, output or exit code of `prepare`.

```json
{ "schema_version": 1, "rev": "<40 hex>", "commit": "present-not-checked",
  "format": "ssh", "tag": "not-named", "key": "none-pinned" }
```

Texts: "The pinned commit carries a signature (<OpenPGP|SSH|X.509|of a kind nosblox
does not name>). nosblox did not check it: no key is pinned to check it against.", "The
pinned commit carries no signature.", "The pinned commit could not be read from the
checkout, so no signature was looked for.", then "The manifest names no tag, so no tag
signature was looked for." With no stored fact: "No source signature fact recorded
yet: prepare records it from the checkout."

**Storage.** Local same-user records, like reports (2.2):

- `inspect` writes each fact beside its report as `<data>/reports/<sha256>.signature.json`
  (compact JSON, at most 16 KiB, atomic write), only for a hash whose report it
  computed and stored in that run: when the report write fails, the fact is not
  written either. A fact is never stored for a file over its cap.
- `prepare` writes the source fact as `<data>/ports/<pkg>/runtime/<rev>/source-signature.json`,
  after its blocklist and approval-store read succeeded, so a revoked hash stores no
  source fact (as no report, 2.2). `inspect` reads it; no other command does yet.
- Both have their own `schema_version` 1 and `deny_unknown_fields`. The report schema
  and `analyzer` are unchanged, so every stored report still loads. A reader uses a
  fact only when its schema, hash or rev and consistency rules hold and every name is
  in escaped form; anything else is treated as missing.

### 2.1.2 Mach-O imports (TV7)

Status: specified 2026-11-28 (coordinator, from the saved TV7 code d8c7b7b and its
review); being finished on the Mac. Numbers marked (code) come from `inspect_macho.rs`.

`inspect_macho.rs` reads a thin Mach-O (32 or 64 bit, either byte order) or every slice of
a fat file: the library load commands and the imported symbol names from the symbol table
(`LC_SYMTAB`), the chained fixups (`LC_DYLD_CHAINED_FIXUPS`) and the bind, weak-bind and
lazy-bind streams (`LC_DYLD_INFO`, `LC_DYLD_INFO_ONLY`). Nothing else is read: no export
trie, relocation, Objective-C metadata or code. All offset maths is checked u64; a wrap
or an out-of-file range ends that walk and keeps what was read. A fat slice is parsed
from its own bytes only.

- File types: `MH_EXECUTE`, `MH_DYLIB`, `MH_BUNDLE` are analysed (`kind` `exe`, `dylib`,
  `bundle`). Any other type, and a static-library slice (`!<arch>\n`), gives
  `format-not-analysed`. A header shorter than 28 (32) bytes is `none`/`malformed`.
  `machine`: `x64`, `x86`, `arm64`, else `other`.
- Load commands: at most `ncmds`, each at least 8 bytes and inside `sizeofcmds` (cut to
  the file); a command that does not fit ends the walk `partial`/`malformed`. Both
  passes of every slice are charged their `cmdsize` to one budget per run of 2 × the
  file size; past it the walk stops `partial`/`bounds`.
- Libraries: `LC_LOAD_DYLIB`, `LC_LOAD_WEAK_DYLIB`, `LC_REEXPORT_DYLIB`,
  `LC_LOAD_UPWARD_DYLIB`, `LC_LAZY_LOAD_DYLIB` (the last also sets `delay-imports`). Each
  takes the next ordinal. Every library command counts toward the library cap, readable
  name or not; an unreadable name (or a name offset below 24) is `partial`/`malformed`.
- Symbol table: an import is a non-`N_STAB` `N_EXT` entry of type `N_UNDF` or `N_PBUD`;
  its library is the high byte of `n_desc`, only in a `MH_TWOLEVEL` image and only when
  0xfd or less (code).
- Chained fixups: only the imports table and its strings; formats 1, 2, 3 (4, 8, 16
  bytes, code). A non-zero version, compressed strings, an unknown format or a
  big-endian file give `partial`/`format-not-analysed`.
- Bind streams: a symbol is an import when a binding opcode follows its name; LEB128
  values at most 10 bytes (code); an unknown opcode is `partial`/`malformed`.
- Fat: big-endian `fat_arch`, at most 44 slices (code); count 0 is `malformed`.
  `CAFEBABE` whose u16 at offset 6 is 45 or more is a class file; any other `CAFEBABE`
  is `macho`, and 45 or more architectures give `none`/`bounds`. `CAFEBABF` (fat64) is
  `macho`, `analysis: none`, `format-not-analysed`.
- Entropy: `high-entropy-section` uses the PE threshold (7.2 bits/byte, 4,096-byte
  minimum) over instruction sections of executable segments; each file byte is measured
  at most once per run (code).
- `LC_CODE_SIGNATURE` sets `signature-block-present` (not checked). `no-imports` is set
  when a slice read without a reason has no import.

| Bound | Value | Scope | Past it |
|---|---|---|---|
| library load commands | 512 | all slices, unreadable names included | `partial`/`bounds` |
| symbol-table imports | 16,384 | all slices | `partial`/`bounds` |
| chained-fixup plus bind imports | 16,384, counted apart | all slices | `partial`/`bounds` |
| bytes of tables and streams walked | file size | run | `partial`/`bounds` |
| load-command bytes walked | 2 × file size | run | `partial`/`bounds` |
| bytes measured for entropy | file size | run | `partial`/`bounds` |
| name terminator search | 4,096 | per name | `partial`/`malformed` |
| name cut | 256 | per name | `full` kept |
| fat slices | 44 | per file | `bounds` |

Report member `macho`, present only when `format` is `macho` and a slice was read (left
out otherwise, so other reports keep their members):
`{ "fat": bool, "slices": [ { "machine", "kind", "linked_libraries", "imported_symbols" } ] }`.
`Members` gains `macho` and `elf` counts, counted like `pe` and `class`.

Evidence: `<install name>!<symbol>`, `<symbol>` when no library is named, or the install
name for a library row. Symbol rows match without the leading underscore, exactly and
case-sensitively; when no row matches, the part before the first `$` is tried once.
Library rows match the install-name stem (last `/` component, cut at the first `.`,
lower-cased).

| Id | Mach-O evidence |
|---|---|
| `network` | libraries `cfnetwork`, `network`, `libnetwork`, `libcurl`, `libresolv`; symbols `socket`, `connect`, `connectx`, `bind`, `listen`, `accept`, `send`, `sendto`, `sendmsg`, `recv`, `recvfrom`, `recvmsg`, `getaddrinfo`, `getnameinfo`, `gethostbyname`, `gethostbyname2`, `gethostbyaddr`, `DNSServiceBrowse`, `DNSServiceGetAddrInfo`, `DNSServiceQueryRecord`, `DNSServiceRegister`, `DNSServiceResolve`, `CFSocketCreate`, `CFSocketCreateConnectedToSocketSignature`, `CFSocketCreateWithSocketSignature`, `CFStreamCreatePairWithSocketToHost`, `OBJC_CLASS_$_NSURLConnection`, `OBJC_CLASS_$_NSURLSession` |
| `process-start` | `posix_spawn`, `posix_spawnp`, `execl`, `execle`, `execlp`, `execv`, `execve`, `execvp`, `execvP`, `fork`, `vfork`, `forkpty`, `system`, `popen`, `OBJC_CLASS_$_NSTask`, `LSOpenCFURLRef`, `LSOpenFromURLSpec` |
| `process-injection` | `task_for_pid`, `mach_vm_read`, `mach_vm_read_overwrite`, `mach_vm_write`, `vm_read`, `vm_read_overwrite`, `vm_write`, `thread_create_running`, `thread_set_state` |
| `keychain-read` (new id: "read saved passwords and keys from the macOS keychain") | `SecItemCopyMatching`, `SecKeychainFindGenericPassword`, `SecKeychainFindInternetPassword`, `SecKeychainItemCopyAttributesAndData`, `SecKeychainItemCopyContent`, `SecKeychainSearchCopyNext` |
| note `loads-libraries-at-runtime` | `dlopen`, `dlsym`, `NSAddImage`, `NSCreateObjectFileImageFromFile`, `NSCreateObjectFileImageFromMemory`, `NSLinkModule`, `NSLookupAndBindSymbol`, `NSLookupSymbolInImage`, `CFBundleGetFunctionPointerForName`, `CFBundleLoadExecutable`, `CFBundleLoadExecutableAndReturnError` |
| note `uses-reflection` | `objc_getClass`, `objc_getRequiredClass`, `objc_lookUpClass`, `NSClassFromString` |

The other ids have no Mach-O rows; libSystem is not a row. The capability set becomes
nine ids with `keychain-read`; the Windows `credential-store` text is unchanged. These
lists are not pinned from a source.

Mac acceptance (VA25) is collected by an agent over SSH on `nosblox-mac`; no step
launches a game, opens a window, approves a hash or writes the default data folder.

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

**The report set.** Which files of a package get a report is decided from the plan or
the runtime record alone, so every command computes the same set:

- A passthrough plan: each native artifact (`deploy::native_artifacts`), source
  archives first, then each written or kept container. A container is an entry of
  `Plan.writes` or `Plan.verified_present` that is not a native artifact and whose
  path ends, ignoring ASCII case, in `.zip`, `.jar` or `.7z`. It is decided by the
  name, not by the content; TV6 would replace both rules.
- A port: `RuntimeRecord.outputs`, in order. A port has no containers.
- An empty set gives the `capability-report` outcome `ran` (2.4).

`read_pinned(root, rel, expected_sha256, cap) -> PinnedRead` is in
`crates/nosblox-core/src/reports.rs`, so `inspect` stays free of file IO. `PinnedRead`
is `Bytes(Vec<u8>)`, `Missing`, `TooLarge { size }`, `Mismatch` or `Unreadable` (a
link, a non-regular file, a path error or an I/O error). Production callers pass
`components::MAX_FILE_BYTES` as the cap.

1. Build the path with `util::safe_join(root, rel)`, where `root` is the freshly
   detected game root or `runtime::runtime_dir`. Then call `util::reject_link` on it.
2. Open once, without following a link. From the open handle's metadata, require a
   regular file that is not a reparse point. Link count is not checked: cargo
   hard-links every build output, and `runtime::measure` and `deploy::file_hash` do
   not check it either. The default share mode is kept, so a file held open by a
   running session still reads.
3. If the length is over the cap, read nothing (`TooLarge`). The caller then shows a
   report with `format: "unknown"`, `analysis: "none"`, `reason: "too-large"`, the
   recorded sha256 and the on-disk size. That report is in `reports`, is never stored,
   is not listed as unavailable, and counts as `not-analysed` (2.4).
4. Otherwise read with `take(cap + 1)` in one pass. The SHA-256 of the bytes read must
   equal `expected_sha256` and the length must not exceed the cap. If not, the result
   is `Mismatch`.

`cache::read_local`, which refuses any link count other than 1, is used here only for
`<data>/cache/<sha256>`; its existing callers are unchanged. A cached archive over its
cap is treated as too large in the same way.

The plan-level read is also in `reports.rs`. It reads each cached archive once, checks
its SHA-256, analyses that buffer, then decodes it with
`components::read_archive_bytes` (made `pub(crate)`) and takes the bytes of each
written file of the report set from the member whose SHA-256 is the planned one.
`install` and the human `plan` use the member bytes they already hold.

**Storage.** Reports are stored at `<data>/reports/<sha256>.json` as compact JSON
(atomic write, at most 1 MiB; a larger report is not stored). Reports and lineage are
local same-user records, not tamper-proof evidence.

- Writers. `inspect`, `install` and `prepare` are the only writers of
  `<data>/reports/`. `plan`, `port-status`, `status` and `fetch` never write there;
  `plan`, `port-status` and `status` compute a report in memory when they hold the
  bytes, or read a stored one under the rule below. `launch` computes, reads and
  writes no report and no lineage. Uninstall, restore and repair never read reports or
  lineage.
- A command that holds the hash-checked bytes always computes the report from them. A
  writer then writes it over whatever is stored, so a planted or stale file is
  replaced. Only reports computed in that run from hash-checked bytes are written.
- A stored report is read only (a) as a diff baseline, or (b) in place of a computed
  one, for a hash that already has a lineage entry in its slot, by a command that does
  not hold the bytes: `status --json`, and `plan --json` or `port-status --json` when
  the archive is not cached or the output file is gone. A stored report is never shown
  for a hash that still needs approval: without the bytes that file has no report.
  `inspect` never uses a stored report.
- A stored report is used only when `schema_version` is known, `sha256` equals the
  file name and `analyzer` equals the current value. A stored report with another
  `analyzer` is never shown; as a diff baseline it gives `reason: "analyzer-changed"`
  (2.3). Any other unreadable file is treated as missing.
- `install` and `prepare` store the reports of the whole report set before the consent
  prompt, also on a run where every hash is already approved and also with `--json`.
  A report is therefore stored before its approval and its lineage entry exist.
  `prepare` stores them after its read of the blocklist and the approval records
  succeeded, so a revoked hash stores nothing.
- The `preview()` call made by `install --expect-plan` computes no report. The
  `plan --json` arm adds its reports after `preview` returns, from its own
  hash-checked read of the cached archive.
- The report and lineage code creates `<data>/reports/` only at the moment it writes a
  file there and creates nothing else; the store constructor creates no directory.
  (The engine itself still creates an empty `<data>` for most commands, as before.)
  `plan --json`, `status --json` and `port-status --json` leave the data folder
  byte-identical.
- A report or lineage failure (I/O, link, size bound, corrupt or unknown-schema file)
  never fails or changes install, prepare, launch, uninstall or repair. The CLI prints
  one `warning:` line on stderr (stdout stays JSON) and treats the file as missing;
  the next successful write replaces it.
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
newest last (a ninth drops the oldest), at most 4,096 keys, 1 MiB, compact JSON.

Appending:

- Only `install` and `prepare` append, each time the native approval gate has returned
  success (`check_execution_approval` or `runtime::check_launch`), whether or not that
  run recorded a new approval. A declined or failed approval appends nothing. `plan`,
  `inspect`, `fetch` and `launch` never write lineage.
- One entry is appended for every file of the report set (2.2), whether or not a
  report could be computed. An entry is skipped when the newest entry under its key
  already has that sha256, so a hash approved before lineage existed gets its entry on
  the next passing run. `approved_at` is `unix:<seconds>`, the time the entry was
  appended.
- The read-modify-write runs under its own lock file `<data>/reports/lineage.lock`
  (`File::try_lock`, retried for at most 2 s), never under `operation.lock`. The file
  is written with `util::atomic_write`. When there is nothing to append, no folder and
  no lock file are created.
- The append is best effort (the failure rule of 2.2). On any failure, including a
  lock that stays taken or a linked path, the command prints one warning on stderr and
  still succeeds: the exit code, the approval record, the plan digest and the install
  do not change. When 4,096 keys exist or the file would pass 1 MiB, a new key is not
  added, with the same warning. A lineage file that is there but cannot be used is
  replaced by the next append, with a warning.
- A key the reader would refuse is never written: a key (`<package id>|<slot>`) over
  4,096 bytes or with a control character. That entry is left out and the other
  entries are appended, so one long file name cannot make the whole record
  unreadable. The CLI prints one warning on stderr, also when nothing else was
  appended: `the lineage record cannot hold a file name that is too long or has a
  control character; N entries were not added`.

**Diff.** `capability_diffs` has an entry for exactly the hashes that have a report in
the same output; a hash with no current report has no diff entry. Each entry is an
object. The baseline is the newest entry under the same key whose hash differs from
the file's. An older entry is never used in place of a baseline whose report is
missing. When one hash fills more than one slot, its diff uses the first slot in
report-set order.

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
| `baseline-report-missing` | the baseline's stored report is missing or cannot be used | all empty | same as `not-analysed` |
| `lineage-unreadable` | `lineage.json` could not be read | all empty; `baseline_sha256` is null | same as `not-analysed` |
| `no-baseline` | no entry with another hash under the key | all empty; `baseline_sha256` is null | "No earlier approved version of this file to compare with." |

The rows overlap, so they are tested in this order and the first that applies wins:
`lineage-unreadable`, `no-baseline`, `baseline-report-missing`, `analyzer-changed`,
`not-analysed`, `not-fully-analysed`, `null`. A first approval of a file nosblox cannot
analyse is therefore `no-baseline`. The four lists hold ids sorted as in the report.

When `notes_added` is not empty, the CLI and the desktop also show: "New notes since
the version you approved before: <note texts>." `removed` and `notes_removed` are in
the JSON only.

`added` is computed even for a `partial` report, so an update cannot hide a new
capability by making itself hard to read.

The archive diff is the version-to-version comparison for everything inside the
archive, including new, renamed and nested members that have no key of their own. A
written or kept container also has its own key and its own diff. The desktop shows
each file's diff under that file; files of the report set that need no approval are
listed under "Other files in this plan that nosblox read". No package-wide diff is
built in this slice.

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

`checks` always holds these nine ids in the order shown. Outcomes are a closed set per
check, listed worst first. The package value is the worst value over its files. The
desktop shows a fixed name and a fixed text per outcome:

| Check, shown as | Outcomes, worst first, with the text shown |
|---|---|
| `hash-pin`, "Pinned hash" | `mismatch` "A file does not match its pinned hash"; `not-checked` "Not compared on this PC yet"; `matches` "Every file matches its pinned hash" |
| `local-approval`, "Your approval on this PC" | `missing` "Not every native file is approved"; `present` "You approved these exact file hashes"; `not-needed` "No native file to approve" |
| `blocklist`, "Your own blocklist" | `listed` "On your own blocklist"; `unreadable` (the blocklist file does not load) "Your blocklist file could not be read"; `not-listed` "Not on your own blocklist" |
| `capability-report`, "Capability report" | `not-available` (at least one file of the report set has no report) "A report is missing"; `not-analysed` (at least one has `analysis: none`, which includes a file over its size cap) "nosblox cannot read at least one file"; `partial` (at least one is `partial` or truncated) "At least one file was read only in part"; `ran` (all are `full`, or the report set is empty) "Every file was read" |
| `built-from-pinned-source`, "Built on this PC from the pinned commit" | `recorded` (a port that nosblox built on this PC from the pinned commit) "Recorded by nosblox"; `not-applicable` "Does not apply". It is not `source-matched`, which needs an independent rebuild. |
| `antivirus` "Antivirus scan", `dependency-scan` "Dependency scan", `reproducible-build` "Independent rebuild" | `not-run` "Not run" |
| `curator-attestation`, "Reviewer statement" | `none` "None" |

What each command sets:

| Command | `hash-pin` | `local-approval` | `blocklist` | `built-from-pinned-source` |
|---|---|---|---|---|
| `plan <passthrough> --json` | `mismatch` when a cached archive, a member taken from it or a kept file does not have the planned hash, or a kept file is missing; else `not-checked` when a source archive is not cached; else `matches` | `not-needed` when the report set has no native file; `missing` when `required_approvals.native` is not empty; else `present` | `listed` when a hash `install` checks is on the blocklist (below); `unreadable` when that check fails for another reason; else `not-listed` | `not-applicable` |
| `status --json` | `mismatch` when a kept file changed; else `not-checked`. Never `matches`: `status` hashes only kept files | `not-needed` when the recorded plan has no native file; `present` when `check_execution_approval` succeeds; else `missing` | `listed` when a hash of the recorded plan is on the blocklist; `unreadable` when the file does not load; else `not-listed` | `not-applicable` |
| `port-status --json` | `not-checked` with no runtime record; `mismatch` when a record exists and `built` is false; else `matches` | `present` when `runtime.approved` is true; else `missing` | `TrustStore::check_hashes` on the recorded output hashes | `recorded` when a runtime record exists; else `not-applicable` |
| `prepare --json`, on success | `matches` | `present` | `not-listed` | `recorded` |

`status --json` computes `capability-report` from stored reports only (2.2), so a file
with no lineage entry counts as missing there. `inspect` prints no `evidence`.

- `level` is `blocked` only when `blocklist` is `listed`: a hash of the package is on
  the local blocklist (`REVOKED_HASH`). Everything else in this slice is `unverified`:
  nosblox has no antivirus, dependency, rebuild or reviewer evidence yet, so `scanned`,
  `source-matched` and `reviewed` cannot be reached. The CLI names only `blocked` and
  `unverified`; the other levels stay in the mock's vocabulary. The desktop reads any
  level other than `blocked` as `unverified`.
- A pin mismatch, a corrupt cache entry, game drift, a changed kept file and a port
  whose outputs fail verification are not levels. They keep their existing errors and
  fields (`PIN_MISMATCH`, `CACHE_CORRUPT`, `game_drift`, `kept_changed`,
  `built: false`) and never set `level`.
- `blocklist: unreadable` covers every other error of `TrustStore::check_hashes`
  (`INVALID_BLOCKLIST`, `PATH_ESCAPE`, `INVALID_HASH`). It appears in `status --json`
  and `port-status --json`: the level stays `unverified`, the command does not fail,
  and install and launch still refuse through the existing gate.
- Where `blocked` can appear. `plan --json` (passthrough) and `prepare --json` keep
  failing with `REVOKED_HASH`, `INVALID_BLOCKLIST`, `PIN_MISMATCH` and `CACHE_CORRUPT`
  exactly as before and then print no `evidence`. The plan's own check covers only the
  archives the plan reads, its writes and its kept files. `install` checks more: every
  hash the package pins (an archive kept in place and the `require-file` pins
  included) and, at the approval step, the game executable. So a `plan --json` that
  succeeds computes its `blocklist` outcome from all of these: the package's pinned
  hashes, the plan's archives, writes and kept files, and the game executable. It can
  succeed with `blocklist: listed` and `level: blocked` for a hash that only `install`
  refuses, and the rest of its output is unchanged. `install` then fails with
  `REVOKED_HASH`; `fetch` does too when the listed hash is one of the package's pins
  (it does not check the game executable). `status --json` reports `blocked` when the
  existing `check_execution_approval` result has code `REVOKED_HASH`
  (`native_approved` and `approval_error` are unchanged), and `port-status --json`
  when a recorded output hash is listed (`runtime.approved` is unchanged).
- Signature facts (2.1.1) are not a check of `evidence`. `checks` keeps its nine ids,
  `EvidenceInput` has no signature member, and no Authenticode or commit signature
  result can change `level`. `signed-valid` is not `scanned`, `source-matched` or
  `reviewed`.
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
  digest: `capability_reports` (object keyed by sha256, one report per file of the
  report set that has one), `capability_diffs` (keyed by sha256, value as 2.3),
  `capability_unavailable` (array, as `unavailable` of `inspect --json` below) and
  `evidence` (2.4). When an archive is not cached yet, its files have no report and
  the `capability-report` outcome is `not-available`. `plan bo2rust --json` (the port
  plan: `package`, `next`, `steps`, `remove`) is unchanged.
- `port-status <package> --json` gains `runtime.reports` and `runtime.diffs` (objects
  keyed by output sha256), `runtime.unavailable` (array) and top-level `evidence`.
  `prepare <package> --json` gains three top-level members in its success output only:
  `reports` and `diffs` (keyed by output sha256, next to `outputs`) and `evidence`. It
  still prints nothing on `NATIVE_APPROVAL_REQUIRED`. A port has no ledger and never
  appears in `status`: its reports, diffs and evidence are only in these two commands.
- `status --json` takes no package and stays an array with one item per ledger. Each
  item gains `evidence` (2.4), computed from that ledger's recorded plan
  (`ledger.plan`), the approval store, the blocklist and the stored reports. Plain
  `status` is unchanged.
- New `inspect <package> [--game-dir <folder>] [--json]`: prints every report nosblox
  can compute now, for both kinds, and no `evidence`. It never downloads or approves
  and writes only `<data>/reports/`. `inspect skycraft` builds its set from the same
  preview as `plan --json` and fails with the same errors. `inspect bo2rust` uses the
  runtime record; with no record it lists each declared output as `runtime-not-built`.
  `inspect --json` prints `{ package, reports: {<sha256>: Report}, diffs: {<sha256>:
  Diff}, unavailable: [{ name, sha256, reason }] }`.
  - `name` is the slot of 2.3 (`artifact:<id>`, the deployed path or the output path).
    `sha256` is null only for a port that is not built.
  - `reason` is one of `archive-not-cached`, `runtime-not-built`, `file-missing`,
    `hash-mismatch`, `unreadable`. A file over its size cap is not unavailable: it has
    the `too-large` report of 2.2.
  - Since 2026-11-19 (2.1.1) it also prints `signatures: {<sha256>: SignatureFact}`,
    one fact per hash in `reports`, and, for a port only, `source_signature`: the
    stored source fact of the pinned rev, or null when none is recorded or the file
    cannot be used (one warning). Human `inspect` adds `  signature: <fact text>` after
    each file's evidence lines and, for a port, a block `SOURCE <package> | rev <rev>`
    with the commit line and the tag line, or the not-recorded line.
- New `fetch <package> --expect-plan <digest> [--approve-download] [--game-dir <folder>]
  [--full-baseline] [--json]` (`skycraft` only): the download step, apart from
  `install`. `--game-dir` and `--full-baseline` mean what they mean for `install`,
  because the digest covers them.
  - It checks the digest against the preview exactly as `install` does
    (`PLAN_CHANGED`). The preview runs the plan's blocklist check and reads the
    approval store. Then it runs the blocklist check on the package's known hashes
    (`REVOKED_HASH` before any acquisition).
  - For each `direct` artifact that is not kept in place it uses the cache entry when
    there is one. An artifact that is not cached needs `--approve-download`; without
    it the command returns `DOWNLOAD_APPROVAL_REQUIRED` and creates no file and no
    folder. The cache folder is created only after the approval, and the download
    itself is the existing `acquire`.
  - It never fetches a `manual` artifact, writes only under `<data>/cache` and
    `<data>/downloads`, never touches the game folder, and writes no approval, report
    or lineage file. It takes no operation lock, like the acquisition step of
    `install`. `--yes` and `--approve-native` do not exist for it.
  - On success it prints, with or without `--json`,
    `{"package":..,"state":"downloaded","cached":[{"filename","size","sha256"}]}` and
    exits 0. `cached` lists every `direct` artifact handled, cached before or
    downloaded now, and `state` is `downloaded` also when nothing had to be downloaded.
  - `install` is unchanged: in JSON mode a missing native approval still returns
    `CONFIRMATION_REQUIRED` (exit 1). No command uses that error as a success signal.
  - No agent runs a real download: fixtures use a pre-cached archive. A `fetch` that
    downloads has never run (section 6, VA18).
- Desktop flow for an archive that is not cached, so the report can be shown before
  native consent: `plan` -> download consent -> `fetch` -> `plan` again -> show the
  reports -> native consent -> `install --approve-native`. The download step counts as
  done only when `fetch` exits 0 and the fresh plan has an empty
  `required_approvals.download`; it is never inferred from an error code.
- Human output of the approval step. Before each `NATIVE APPROVAL:` line (`install`
  and port `prepare`) the CLI prints the state of that file's report from the table
  below, then the diff text of 2.3. The lines go to the stream of the
  `NATIVE APPROVAL:` line: stdout for `install`, stderr for `prepare`.
  `install --json` prints none of them and still stores the reports. When the manifest
  declares runtime downloads, one line comes before the first state sentence: "This
  package says it downloads more code when it runs." `launch` is unchanged: its
  `NATIVE APPROVAL:` lines are printed as before, with no state sentence.
- Human `plan` prints, after the write list, one block per file of the report set:
  `REPORT <slot> | sha256 <hash>`, the state sentence and the diff text. It prints
  only closed-set text, counts and notes. Human `inspect` prints the same blocks and
  adds the escaped evidence lines (`    <capability id>: <entry>`); file-derived
  strings appear only there and in JSON, in the escaped form of 2.1. A port that is
  not built prints `REPORT <output> | not built`.
- No output holds a bare `can:` line: a report with no capability gets none.

State sentences, one per file, used by the CLI human output and by the desktop:

| Report | Shown |
|---|---|
| `full` with capabilities | one line, for example `  can: use the network (9), start other programs (2)`, then one line of notes when the report has any: `  notes: <text>; <text>`, in id order |
| `full` with no capability | "None of the listed capabilities found in what nosblox read. This is not a safety result.", then the notes line when the report has any |
| `partial` | the `can:` line when the report has a capability, the notes line when it has any, then "Only part of this file could be read (<reason>). The list may be incomplete." |
| `none`, `reason: format-not-analysed` | "nosblox cannot read this kind of file yet (<format>). No capability list." |
| `none`, any other reason | "nosblox could not read this file (<reason>). No capability list." |
| no report | "No capability report: <text>." The text is "the archive is not downloaded yet" (`archive-not-cached`), "the port is not built yet" (`runtime-not-built`), "the file is not there" (`file-missing`), "the file does not match its recorded hash" (`hash-mismatch`) or "the file could not be opened" (`unreadable`). |

The CLI prints `<reason>` and `<format>` as their ids. The desktop shows them in plain
words, for example "its layout is damaged or unexpected" for `malformed` and "macOS
program" for `macho`, and words `unreadable` as "the file could not be read".

### 2.6 Local blocklist commands (TV5)

`blocklist add <sha256> --reason <text> [--yes]`, `blocklist remove <sha256> [--yes]`
and `blocklist list [--json]`. They edit `<data>/blocklist.json` (schema in
README.md). The reader fails the whole file on one bad entry, which blocks every
install and launch, so the writer never publishes a file the reader would refuse. The
entry checks are one function used by the reader and by both writers
(`TrustStore::blocklist_entries`, `blocklist_add`, `blocklist_remove`).

- Without `--yes`, `add` and `remove` print the entry and ask with the existing
  confirmation prompt; anything but a typed YES is `CONFIRMATION_REQUIRED` and nothing
  is written.
- A hash that is not 64 lower-case hex is `INVALID_HASH`. A reason that fails the
  bounds below, a candidate that fails validation and a file that does not load are
  `INVALID_BLOCKLIST`.
- `list` takes no lock and writes nothing. Its human form prints `<sha256>  <reason>`
  per entry. `list --json` prints the file's own shape,
  `{"schema_version":1,"revoked":[{"sha256","reason"}]}`, with an empty list when the
  file is absent.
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
  kept). `remove` of a hash not listed changes nothing and says so. Both exit 0.
  Removing the last entry writes an empty `revoked` list. The file is written as
  pretty JSON with a new entry last.

Adding a hash never deletes anything; uninstall and restore stay usable (existing
rule). A removed entry needs the same confirmation.

### 2.7 Desktop (TV8)

- The plan dialog (SkyCraft) and checklist step 3 (BO2Rust) show, per file to approve:
  the state sentence of 2.5 (with the capability list and counts for `full` and
  `partial`), the notes, and the diff text of 2.3. A report with `analysis: none` is
  never drawn as an empty capability list.
- Consent is disabled until a `full` report, or the fixed `partial`, `none` or
  no-report sentence, is shown for every file to approve. Consent text stays "Approval
  is consent, not a safety verdict." Approval stays possible in every report state,
  including the no-report sentence. One exception: consent is off while
  `evidence.level` is `blocked`, with a fixed notice, in checklist step 3 and in the
  plan dialog. For SkyCraft a listed hash of the plan's own files makes the plan
  itself fail with `REVOKED_HASH`, shown as before. When the plan succeeds and its
  evidence says `blocked` (2.4: a hash that only `install` checks), the plan dialog
  shows that in its list of checks and turns consent off; `install` would refuse with
  `REVOKED_HASH`.
- The evidence list (2.4) is reachable from the trust badge. The badge reads
  `evidence.level` from `status --json` and `port-status --json`.
- The hard-coded SkyCraft capability prose is replaced by report data plus the
  manifest's runtime-download declaration. The package page reads the reports when
  the player presses "Show capability reports", not when the page opens.
- When a report is not available because the archive is not cached, the dialog says
  so and offers the download step first. It also offers it when a file to approve has
  neither a report nor a reason and the plan lists a download. That step is a separate
  desktop bridge command `fetch`, which builds exactly
  `fetch <package> --expect-plan <digest> --approve-download --json`. It requires the
  download consent, always sends `--expect-plan`, and never passes `--yes` or
  `--approve-native`. The existing `install` bridge command is unchanged. The members
  of `install_plan` and `status` reach the window as the CLI printed them.
- Port backend. `port-status` reaches the window only through `status_view`
  (apps/desktop/src-tauri/src/ports.rs). Its template has `"reports":{}`,
  `"diffs":{}` and `"unavailable":[]` under `runtime` and a top-level
  `"evidence":null`. These members are optional: they are copied in a separate step
  after `project` (as `session.join` is), not added to its pointer list, and an absent
  or malformed member keeps the default and is never an error.
- The backend admits in `runtime.reports` and `runtime.diffs` only keys equal to a
  `sha256` in `/runtime/outputs`, at most 16 entries, each at most 64 KiB of JSON. A
  report whose own `sha256` differs from its key is dropped. `runtime.unavailable` is
  admitted as at most 16 entries, each rebuilt from `name`, `sha256` and a known
  `reason`. Anything else is dropped and the window shows that file as "not
  available". `evidence` is admitted only as an object of at most 16 KiB.
- Checklist step 3 reads reports, diffs and evidence from `port_status` only. The
  backend cuts the `port_prepare` result to exactly `package`, `rev`, `runtimeDir`,
  `outputs` and `approved` (`prepare_view`), and the window keeps only those five too.
- Frontend types: `PortStatus` (types.ts), `emptyPortStatus()` (ports.ts) and the mock
  hold the same members with the same defaults.
- Remote or file-derived strings (DLL names, class names, member paths) are untrusted
  text: bounded and rendered through the existing `visibleText` and `<bdi>` helpers.

### 2.8 Later rows (not built now)

Status 2026-11-28: this table is the plan of 2026-11-14. Since then TV6 and TV7 are
built, TV10 and TV11 have their local slice (2.11) and TV12 is built as a fact; TV9
and TV13 are as below. docs/backlog.md holds each row's current status.

| Row | What | Why later |
|---|---|---|
| TV6 | Content-based native rule: a written file needs approval when its report shows PE, Mach-O, ELF, class files, or a container holding them, replacing the id and extension rule | changes the deploy approval gate (high risk); needs TV1 reviewed first |
| TV7 | Mach-O import analysis for the Mac's BO2Rust outputs | needs a Mac check |
| TV9 | Antivirus scan at install (Windows attachment scanning) | a real test trips Defender on Emma's PC: needs Emma |
| TV10 | Online revocation and malware reports (NIP-56) | NIP-56 `x` reports need an event that holds the file; no such events exist yet |
| TV11 | Curator attestations (NIP-32) and reproducible-build evidence | needs a verifier service and curators. NIP-32 labels target only `e`, `p`, `a`, `r` or `t`, so an attestation also needs a published release event (or URL) to label, with the artifact hashes carried as label data. No such events exist yet |
| TV12 | Authenticode verification (`WinVerifyTrust`) | **Built 2026-11-19** as a signature fact (2.1.1, ADR 0015), shown by `inspect` only. Not built: the desktop surface, checking a deployed written file on disk, catalog signatures, revocation |
| TV13 | PE export-forwarder analysis (a DLL that forwards its exports to a listed API adds nothing to a report today) | needs its own bounds, a VA2 hostile case and `X.#ordinal` handling, and must not change `imported_functions` or `no-imports` |

### 2.9 Windows and macOS

- Nothing in this document has been compiled or run on macOS yet. The analyser, the
  report store and the zap modules of `nosblox-social` hold no platform code, apart
  from the no-follow open in `reports.rs` (`O_NOFOLLOW` on Unix, the reparse-point
  flag on Windows) and the wallet sink (3.9).
- Tests that exist for Windows only: `crates/nosblox-cli/tests/reports_prepare.rs`
  (the whole file, so the `prepare` cases of VA6, VA7, VA14 and VA15 have no macOS
  test), the two real-CLI bridge tests of the desktop (`fetch` and the plan members),
  the desktop's no-identity zap test and the locked-history-file test of
  `nosblox-social` (`zt6_a_locked_history_file_keeps_its_entries`). Live SkyCraft
  checks are Windows-only by design.
- Link controls. The folder-link controls of VA5 and VA14 use a junction on Windows
  and a symbolic link on Unix and run by default. The two file-symlink controls are
  `#[ignore]` on Windows, which needs the create-symbolic-link privilege, and always
  run on Unix.
- On the Mac every BO2Rust output is Mach-O. Until TV7 its report is `analysis: none`,
  the `capability-report` outcome is `not-analysed`, the diff reason is `no-baseline`
  on the first approval and `not-analysed` once an earlier entry exists, and the
  dialog shows the fixed `none` sentence (2.5). Approval stays possible.
- Signature facts (2.1.1). Authenticode is asked on Windows only (`cfg(windows)`); every
  other platform reports `not-checked` with `reason: other-platform`, so on the Mac a
  BO2Rust output is `not-pe` (Mach-O) and anything else is `other-platform`. The pure
  parts (the answer-to-fact mapping, name escaping, the commit parser and the stores)
  compile everywhere and their tests run on every platform; the tests that call
  `WinVerifyTrust`, the flag test and the `prepare` test of VA20 are Windows only.
  The commit read runs on macOS through the same `run_tool` as the build, but has not
  been compiled or run there.
- Port fixtures take output names from the loaded package, never a hard-coded `.exe`.
- Zap backend tests build the hub with the test-only constructors `from_loaded` and
  `from_loaded_with_zap_client`, not the Windows-only `new_for_tests`.

### 2.10 Content-based approval rule (TV6)

Status: built 2026-11-28 (lane ea76493, fix round e3f235d, merge 283b720). Fixture-tested on the Mac and Windows: 23 of 23 mutation checks caught, 420 crash cases. VA33 ran read-only on the real SkyCraft archive. Emma approved the merge on 2026-11-28 ("Yes, merge TV6"), after seeing that `SkyCraft-Minecraft.zip` now asks for its own approval. No live install has run under the new rule (gate 2). high_risk.

#### 2.10.1 The rule

For a passthrough plan, the approval set is the union of two rules. Each member carries an `approval` list of reason ids, in the vocabulary of `ports/release.rs` plus `artifact-id` and `content-not-read`.

- **Floor (name rule, kept).** Source archives with artifact id `skycraft` or `skse64` (`artifact-id`). Written or kept files whose name ends, ignoring ASCII case, in `.exe`, `.dll` or `.asi` (`native-name`). Nothing the floor names can be removed by content, a report or a store.
  - Recommended extension, for Emma: also `release::NATIVE_SUFFIXES` (`native-name`) and `catalog::SCRIPT_SUFFIXES` (`script-name`), so both install paths use one list.
- **Content rule.** It applies to every written or kept file the floor does not name. It is decided only from the bytes read and hash-checked in the same run, and from the report computed from those bytes in that run (2.10.3). It needs no member walk: any container needs approval.

**Fail-closed table.** The first row that applies wins. "Bytes" means the hash-checked buffer.

| Outcome | Approval | Reason id |
|---|---|---|
| zero bytes, and the plan pins size 0 and the SHA-256 of nothing | no | none |
| bytes not held: archive not cached, member missing, hash mismatch, unreadable, link | yes | `content-not-read` (install cannot write such a file anyway, so it fails first with its existing error) |
| kept file over its cap (`too-large`) | yes | `content-not-read` |
| written member over 128 MiB | (existing refusal: the guarded reader does not decode it) | n/a |
| `format` `pe`, `class`, `macho`, `elf`, any `analysis` (`full`, `partial`, `none`) | yes | `native-code` (plus `partial-analysis` when not `full`) |
| `format` `zip` or `sevenz`, any analysis, including `partial` for skipped, truncated, nested-too-deep, duplicate names, bounds, malformed | yes | `container` |
| `members` not null in any other format (appended or unreadable archive, a ZIP with bytes after its end record) | yes | `container` |
| `unknown` whose bytes start with a code or opaque-container marker: `MZ` (no PE header), `#!`, gzip `1F 8B`, cab `MSCF`, rar `Rar!\x1A\x07`, BSA `BSA\0`, or tar `ustar` at offset 257 | yes | `native-code` for `MZ` and `#!`; `container` for the rest |
| `unknown`, `none`, `format-not-analysed` or `empty`, no members, no marker | **no** (plain data: textures, plugins, configs) | none |
| a report whose `schema_version` or `analyzer` is not this build's | yes | `content-not-read` (only reports made in this run are used, so this row cannot occur; it exists so a future change fails closed) |

**Where the line for plain data is.** A file needs no approval only when it has no archive and no code format, and does not start with a listed marker. A script without `#!` (`.bat`, `.ps1`, `.vbs`) is plain data by content. It is caught only if Emma accepts the extended name floor. Papyrus `.pex` (`FA 57 C0 DE`) is not on the marker list by default (an Emma item). Fat64 `CAFEBABF` is `macho` after TV7, so it is `native-code`.

#### 2.10.2 Report set

- **Current (2.2):** "A passthrough plan: each native artifact (`deploy::native_artifacts`), source archives first, then each written or kept container. A container is an entry of `Plan.writes` or `Plan.verified_present` that is not a native artifact and whose path ends, ignoring ASCII case, in `.zip`, `.jar` or `.7z`. It is decided by the name, not by the content; TV6 would replace both rules."
- **New:** "A passthrough plan: each file of its approval set (2.10.1), source archives first, then written and kept files in plan order. Every container is in the approval set, so a file named `x.dat` that holds a ZIP gets a report, and a file named `x.zip` that holds none is decided by its content. When a file's bytes are not held in that run, the set falls back to the floor plus every other file, listed as `content-not-read`."

#### 2.10.3 Content source per command

Stored reports are display only. They never narrow the approval set.

| Command | Content source | Gate |
|---|---|---|
| `plan --json` | the cached archive read in this run (hash-checked) and kept files via `read_pinned`. Not cached: every non-floor file is `content-not-read`, and `approvals_digest` is null. | lists `required_approvals.native` with `approval` |
| human `plan` | the member bytes it holds | prints the list |
| `install` (CLI `install_approval` and `Engine::install` before the ledger exists, deploy.rs gate at line 1172) | the bytes it is about to write (`Change.bytes`, hash and size checked against `Plan.writes`), and kept files via `read_pinned` in the same run | floor plus content rule |
| `repair` forward while game writes remain (deploy.rs gate at line 1297, state before `Deployed`) | the transaction's durable post-images `transactions/<id>/post-<index>` via `read_pinned` (hash and size checked; written before the first ledger commit, deploy.rs line 1234), and kept files from the game folder | floor plus content rule. A missing approval is refused with `APPROVAL_REQUIRED` and the remedy `nosblox repair <pkg> --rollback`, which needs no approval (the WIP message is reused) |
| `repair` of a `Deployed` ledger, `launch`, `status` | none | floor and recorded approvals only (`check_execution_approval`, unchanged). The blocklist check is unchanged: every written, kept and source hash plus the game executable, on every launch |
| `repair --rollback`, `uninstall` | none | no approval gate (unchanged; revocations leave them usable) |
| `prepare`, pinned-release paths | unchanged | every port output is native; the release rule stays in `release.rs` |

`launch --approve-native` (WIP) is not added. 2.2's sentence "`launch` computes, reads and writes no report and no lineage" stays true.

**Memo (S4).** One run keeps a map from SHA-256 to the decision and its report. Each distinct hash is analysed at most once per run, and the report set, the state sentences and the gate share that one analysis.

#### 2.10.4 Consent binding (S2)

- `required_approvals.native[]` items gain `approval`, an array of the reason ids above, in `REASONS` order: `{ "name", "size", "sha256", "source", "approval": ["container"] }`.
- `plan --json` gains a top-level `approvals_digest`, outside `plan` and outside `digest`. It is the SHA-256 of the compact JSON
  `{"schema_version":1,"analyzer":<ANALYZER>,"native":[{"sha256","size","approval"}…]}`
  over the **missing** approvals, sorted by `sha256`, one entry per hash. It is null when `digest` is null, or when any file is `content-not-read` because its archive is not cached.
- `install` gains `--expect-approvals <hex>`. It is required whenever `--expect-plan` and `--approve-native` are both given; without it the command returns `PLAN_CHANGED`.
  - After `prepare` and the plan-digest check, and before any approval write, install computes its missing set from its held bytes and the same digest. A different value is `PLAN_CHANGED`, with its existing message: no approval or install write was made.
  - The store changing between plan and install (an approval or a revocation) changes the digest, so the player sees a fresh plan.
- The human CLI binds by being the same run: the lines printed are the set approved.
- The desktop `install` bridge command gains `expect_approvals` and passes it. The 2.7 sentence changes (section 3).

#### 2.10.5 Upgrade path (S1)

- `launch`, `status` and repair of a `Deployed` ledger keep the floor. They never newly block an existing deployment.
- This never loosens anything: these commands checked exactly the floor before TV6. Files that only the content rule names were deployed under the outer archive's approval, which the player gave. The blocklist still covers every written hash at every launch, so revocation works through `blocklist add`.
- What it does not give: deleting an approval record for a file that only the content rule covers does not stop a later launch. Revocation is the blocklist.
- An interrupted transaction from before TV6 may be refused forward. Rollback stays available with no approval, then install shows the consent screen.
- No deployment exists on Emma's PC today (SkyCraft is not installed).

#### 2.10.6 JSON members

- `required_approvals.native[].approval` and top-level `approvals_digest` (`plan --json`).
- `install --expect-approvals`.
- No change to `Plan`, `plan_digest`, the ledger, the approval record (`NativeArtifact`, closed) or `status --json`.
- The WIP `status` member `native_missing` and the core `basis` enum are not added. The ids live as strings, like `release::REASONS`.

#### 2.10.7 Crash injection and repair

TV6 adds no ledger step. Install's gate runs before the ledger and the transaction exist, and approvals are written before the first ledger commit.

- **Existing matrix extended.** The fault-at-every-step matrix, including the kept-in-place variant, is run on a plan that also writes `Data/x.bin` holding a PE and `mods.zip` holding a JAR. It converges to deployed or restored with no partial application.
- **Approval deleted mid-transaction.** With the content approvals deleted after a crash at each step before `Deployed`, forward repair refuses with the rollback remedy and writes nothing. `--rollback` converges to restored.
- **Revocation.** A blocklisted content-rule hash makes `launch` fail with `REVOKED_HASH`, while `uninstall` and `--rollback` succeed.
- **Crash after approvals, before the ledger.** A fresh `plan --json` lists nothing missing. An install sent the old `approvals_digest` gets `PLAN_CHANGED`.

#### 2.10.8 VA rows

Each row names a mutation that must make it fail.

| ID | Check | Negative control | Mutation check |
|---|---|---|---|
| VA26 | Fail-closed table: one fixture per row, as a pure function of (bytes, report) | a DDS-shaped plain file and an empty pinned file need none | delete any one row's arm, or change `matches!(format, …)` to drop `elf` or `macho` |
| VA27 | B1: a ZIP, a 7z and a JAR holding a Mach-O, an ELF, a gzip or only text, at layer 1 and layer 4, each need approval (`container`); a file named `x.dat` that is a ZIP needs it; `x.zip` that is plain text does not | text-only `x.txt` | make the gate read `members.pe + class` (the WIP rule) |
| VA28 | Content source: a planted stored report saying "plain data" for a PE written as `x.bin` changes neither `install`'s nor `plan --json`'s set. `launch` and `status` on a pre-TV6 fixture ledger are unchanged and read no file (byte-identical data folder) | the same plan without a planted report | route install through the store (WIP `Cached`) |
| VA29 | Consent binding: `approvals_digest` is stable for the same bytes and store; install with a wrong or missing `--expect-approvals` is `PLAN_CHANGED` with no write; an approval recorded between plan and install is `PLAN_CHANGED` | the matching digest installs | drop the comparison, or hash the plan only |
| VA30 | Floor and upgrade: every name-rule file still needs approval whatever its content (a `.dll` holding text) | a `.dll` already approved is not asked again | let content remove a floor entry |
| VA31 | Crash and repair (2.10.7) | rollback needs no approval | gate the rollback path |
| VA32 | Memo: each distinct hash is analysed once per run (test counter) | two slots with one hash: one analysis | remove the map |
| VA33 | Real SkyCraft archive, read-only, `#[ignore]` (`NOSBLOX_TEST_SKYCRAFT_ARCHIVE`, SHA-256 checked): record the approval set of the real plan's writes, expected to include `SkyCraft-Minecraft.zip` (`container`) | the outer archive keeps `artifact-id` | n/a (measurement for Emma) |

**Windows-only parts of TV6:**
- VA33: the cached `SkyCraft-0.1.2.zip` is on Emma's Windows PC.
- The desktop real-CLI bridge tests.
- The `cfg(windows)` deploy tests (deploy.rs has 30 `cfg(windows)` markers). New TV6 tests go outside them, and each must be checked.
- Any live install (gate 2, Emma).

**Portable:** the SkyCraft-shaped PE and JAR fixtures are synthetic bytes from `tests/inspect_support.rs` (`std` only), and `cli src/reports_tests.rs` has no `cfg(windows)`. So VA26 to VA32 run on the Mac.

#### 2.10.9 Section 5 text

> TV6 is `high_risk`: it changes the deploy approval gate (install, forward repair) and the consent binding. Review budget, declared at the start of the build: one independent review after implementation, one fix round, one recheck. Open findings after that go to the backlog, not into another loop. The build starts from this text. It reuses only the WIP's `PlanFile`, `plan_files`, `pinned_empty`, the gate ordering (blocklist, then the set) and the rollback remedy message (f63f22a).

---

#### 2.10.10 Decisions (TV6)

**Taken, each with its default and one line why:**

1. **Container rule: every ZIP, JAR or 7z needs approval.** Why: it matches `release.rs`, and B1 can't be reopened by a later analyser.
2. **Member counts `macho` and `elf` are added in TV7.** Why: they complete the display. TV7 bumps the analyser anyway.
3. **Stored reports never narrow the approval set.** Why: they are same-user files written before approval (2.2) and not tamper-proof.
4. **`launch`, `status` and repair of a `Deployed` ledger keep the floor; no `launch --approve-native`.** Why: they never newly block a deployment, and the blocklist still covers every written hash.
5. **Forward repair while writes remain uses the content rule, from post-images.** Why: those are the exact bytes repair writes, and rollback is always the way out.
6. **A separate `approvals_digest`, with `PLAN_CHANGED` on mismatch.** Why: `fetch`'s `--expect-plan` stays unchanged, and the desktop already handles that code.
7. **Fat64 is recognised, not analysed.** Why: it is the smallest code, it fails closed under TV6, and fat64 is rare.
8. **`CAFEBABE` that is not a class file is always `macho`.** Why: it closes the hole where a count of 65,536 or more falls to `unknown`.
9. **`keychain-read` is a new capability id.** Why: a capability text must not name the wrong platform. Changing the shared text would blur the Windows sentence.
10. **ANALYZER is 2 for TV7 only.** Why: TV6 changes no parser, so baselines are reset only once.
11. **Command-walk budget of 2 × file size.** Why: two passes, the same rule as the scan budget.
12. **Pinned-empty files need no approval.** Why: the WIP and `release.rs` both do this.

**Emma's answer, 2026-11-28.** She approved the merge ("Yes, merge TV6") after being told that `SkyCraft-Minecraft.zip` newly asks for approval. VA33 measured the real plan's set: the outer `SkyCraft-0.1.2.zip` (`artifact-id`), `SkyCraft.dll` (`native-name`) and `SkyCraft-Minecraft.zip` (`container`, new). That answers item 1. Items 2 to 4 shipped with their defaults; she was not asked about each one separately, so each stays open for her to change.

**Only Emma can decide.** None of these weakens a gate, but each changes what a player must approve:

1. **The concrete new approval list for SkyCraft.** It includes `SkyCraft-Minecraft.zip` and any other written container. It is in her 2026-11-19 "complete all", but she should see the VA33 measurement before merge.
2. **"Every container" instead of 2.8's "a container holding them".** Default: every container.
3. **Extending the name floor** to `release::NATIVE_SUFFIXES` and `SCRIPT_SUFFIXES`. Default: yes. Its effect on SkyCraft is not measured.
4. **The marker list.** Default: `MZ`, `#!`, gzip, tar, cab, rar and BSA count; Papyrus `.pex` does not.
5. **For her information:** an interrupted pre-TV6 transaction may need a rollback instead of forward repair. A content-only approval is revoked through the blocklist, not by deleting the record.

---

### 2.11 Curator records: the local slice (HX15, TV10, TV11)

**Status.** Built 2026-11-28 (merge 4485e0a, fixture-tested on the Mac and Windows; independent review and one fix round). The relay fetch, real keys and real records are still missing (2.11.13).

**What it does.** A curator's review, revocation, malware report, build-provenance attestation or rebuild record reaches nosblox as a signed Nostr event, in one of two ways:
- a bundled file in `registry/catalog/`;
- a file the player imports with `nosblox catalog import-records`.

**Where it is checked.** In core, offline, against curator public keys pinned in the catalog. nosblox:
- never fetches from a relay;
- never publishes anything;
- never signs;
- never holds a secret key.

AGENTS.md "No antivirus scan or online revocation" stays as it is.

**Platforms.** The Mac (Apple Silicon) is now the primary development machine. Every test in this section runs on macOS and Windows unless it is marked **Windows only**.

#### 2.11.1 Rules

1. **Records are data.**
   - No tag or content value ever becomes a path, a command, a URL that nosblox opens, or a fetch.
   - URLs are compared and shown as text only.
2. **No verdicts.**
   - A record names a check: who, which exact SHA-256, when, and what.
   - It never raises `level`: VA8 still holds, and `scanned`, `source-matched` and `reviewed` stay unreachable.
   - It never grants or skips consent, and never removes a blocklist entry.
   - The hub-redesign 4.3 words are refused in every positive record.
3. **Fail closed for revocations, fail quiet for positive facts.** This is defined per path in 2.11.6.
4. **Only pinned keys count.** A record from a key that `curators.json` does not list:
   - never blocks;
   - is never shown on an item page;
   - only appears in `check-records` and `import-records` output as `skipped: unknown-key`.
5. **Revocation is terminal (3.3).**
   - No record, `expiration` tag, deletion request or later event lifts a revocation.
   - Kind 1985 and kind 1984 are regular events: nothing replaces them.
6. **Uninstall stays usable.**
   - Records join the gate only through `TrustStore::check_hashes`, which install, replay, approval and launch call.
   - Uninstall, restore, repair-rollback, `remove`, `release remove`, `stop` and `user-file forget` never read the record store.

#### 2.11.2 Trust root: `registry/catalog/curators.json` (`nosblox-catalog-curators/v1`)

```json
{
  "schema": "nosblox-catalog-curators/v1",
  "curators": [
    {
      "pubkey": "79be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798",
      "name": "Fixture curator",
      "roles": ["curator"],
      "status": "active",
      "added_on": "2026-11-28",
      "added_by": "Fixture",
      "evidence": "Synthetic test key (secret key 1); fixtures only, never shipped."
    },
    {
      "pubkey": "<x-only public key of synthetic secret key 4, computed in the test>",
      "name": "Fixture old curator",
      "roles": ["curator"],
      "status": "retired",
      "added_on": "2026-11-01",
      "added_by": "Fixture",
      "evidence": "Synthetic test key.",
      "retired_on": "2026-11-20",
      "retired_reason": "Rotated to a new key."
    }
  ]
}
```

**Validation.** Any failure gives `INVALID_CATALOG` (fail closed, as HX9 does).
- No unknown member.
- At most 16 keys.
- `pubkey` is 64 lower-case hex and parses as a BIP-340 x-only key. Pubkeys are distinct and names are distinct.
- `roles` is a non-empty, duplicate-free subset of `curator` and `verifier`.
- `status` is `active` or `retired`. `retired_on` and `retired_reason` are present exactly when the key is retired.
- Dates are `YYYY-MM-DD`.
- Every string passes HX9's `check_strings`: no `UNRESOLVED`, no verdict word.

**Today.** The repository ships **no** `curators.json`. A missing file means no pinned key, so every signed record is `unknown-key`.

**Synthetic keys.** Fixtures use the secret keys 1, 2, 3 and 4:
- 1 is the curator. Its pubkey is the x-coordinate of G.
- 2 is the verifier (`c6047f9441ed7d6d3045406e95c07cd85c778e4b8cef3ca7abac09b95c709ee5`).
- 3 is an unpinned key and also the NIP-94 file publisher (`f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9`, the BIP-340 vector 0 key).
- 4 is the retired curator.

A repository test fails if a shipped `curators.json` contains any fixture key.

**Adding a key.**
- One reviewed commit to `curators.json`.
- The key comes only from the curator's own source, with Emma's approval. This mirrors the `tipRecipients` rule.
- `evidence` names that source and the date.

**Retiring a key.**
- Set `status: retired`, `retired_on` and `retired_reason`. A key is never deleted.
- Effect: positive facts from a retired key are no longer shown, whatever their `created_at`, because a stolen key can backdate.
- Revocations from a retired key keep blocking (fail closed).

**Roles.**
- `curator` may sign all five record types.
- `verifier` may sign `build-provenance` and `rebuilt-and-matched` only.
- A revocation blocks only when its key has the `curator` role.

#### 2.11.3 Record formats

**Kinds used.** Only standard NIPs:
- NIP-32 labels (kind 1985) for reviews, revocations and the two TV11 records;
- NIP-56 reports (kind 1984) for malware reports;
- NIP-94 file metadata (kind 1063) as supporting data for a report.

**Alternatives considered and not used:**
- NIP-78 (kind 30078) is meant for app data that skips interoperability.
- NIP-85 assertions are addressable web-of-trust scores.
- An addressable custom kind would be an invented kind.

**No NIP defines a revocation or a rebuild result.** Both are NIP-32 labels in the nosblox namespace, which is a nosblox vocabulary on a standard kind, not a new kind.

**Namespace.** `L` = `nosblox.trust`, the namespace architecture.md 4.11 layer 6 already names. It is not reverse-DNS, because nosblox has no domain. Emma may change it before anything is ever published.

**Envelope (every record), checked in this order.** Any failure is an integrity failure.
- **Members.** Exactly `id`, `pubkey`, `created_at`, `kind`, `tags`, `content` and `sig`. No other member and no duplicate member. The types are those of NIP-01.
- **Hex fields.** `id` is 64 lower-case hex, `pubkey` is 64 lower-case hex and a valid x-only key, and `sig` is 128 lower-case hex.
- **`created_at`.** An integer from 0 to 4,294,967,295.
- **Tags.** 1 to 32 tags, each with 1 to 8 strings, each string at most 1,024 bytes.
- **Content.** At most 4,096 bytes. The whole event is at most 16 KiB.
- **Text.** No string contains a control character or a bidi format character (U+061C, U+200E, U+200F, U+202A to U+202E, U+2066 to U+2069). This sidesteps the NIP-01 escaping rules: with no control characters, serde_json compact output equals the NIP-01 serialization.
- **`id`.** Must equal SHA-256(`serde_json::to_vec(&(0, pubkey, created_at, kind, tags, content))`). This is the same call `nostr` 0.45.5 makes in `EventId::compute`.
- **`sig`.** Must be a valid BIP-340 signature over the 32 `id` bytes with `pubkey`.

The examples below use a synthetic file:
- `created_at` 1795867200 is 2026-11-28T12:00:00Z;
- `x` is the SHA-256 of empty input (a stand-in hash);
- the URL is `https://example.test/fixture/releases/download/1.0.0/fixture-1.0.0-windows.zip`.

`id` and `sig` are computed by the fixture generator. It signs with `sign_schnorr_with_aux_rand` and 32 zero bytes of aux, so the signatures are deterministic and BIP-340 vector 0 can be reproduced.

**R1. Review (HX15), kind 1985**

```json
{
  "id": "<64 hex, computed>",
  "pubkey": "79be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798",
  "created_at": 1795867200,
  "kind": 1985,
  "tags": [
    ["L", "nosblox.trust"],
    ["l", "reviewed", "nosblox.trust"],
    ["r", "https://example.test/fixture/releases/download/1.0.0/fixture-1.0.0-windows.zip"],
    ["x", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"],
    ["read", "install-scripts"],
    ["read", "capability-report"],
    ["read", "licence"]
  ],
  "content": "Read the install script and the capability report of this exact file.",
  "sig": "<128 hex, computed>"
}
```

- **Tags.**
  - Exactly one `L`, one `l` (`reviewed`, with the namespace as its mark), one `r` and one `x`.
  - 1 to 7 distinct `read` values from HX9's `READ_ITEMS`.
  - An optional NIP-40 `expiration`, as 1 to 10 ASCII digits.
  - No other tag.
- **Content.** An optional note.
- **Binding to the catalog.**
  - `x` must be an artifact hash pinned by some entry: v1 `artifacts` or v2 `release.artifacts`.
  - `r` must equal that artifact's manifest `source_url` exactly.
- **Why `r` and `x`.** NIP-32 targets only `e`, `p`, `a`, `r` or `t`. The pin's official URL is the target, and the hash is label data. This is the form the TV11 row already names.

**R2. Revocation (HX15), kind 1985.** Same envelope.

```json
"tags": [
  ["L", "nosblox.trust"],
  ["l", "revoked", "nosblox.trust"],
  ["r", "https://example.test/fixture/releases/download/1.0.0/fixture-1.0.0-windows.zip"],
  ["x", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"]
],
"content": "Upstream withdrew this release: its installer writes outside the game folder."
```

**Revocation core.** A record that has all of the following blocks every hash in its `x` tags:
- an envelope that passes;
- a pinned key with the `curator` role, active or retired;
- kind 1985;
- an `l` tag of `revoked` with the mark `nosblox.trust`;
- at least one `x` tag holding 64 lower-case hex.

Deviations still block, with a warning:
- extra or missing tags give `extra-tags-ignored` or `target-missing`;
- `expiration` gives `expiration-ignored`;
- an out-of-range date gives `date-out-of-range`;
- a missing or verdict-word reason gives `reason-not-shown`.

The hash does **not** have to be pinned by the catalog. A revocation is honoured for any hash that `check_hashes` is asked about: port outputs, pinned-release artifacts and user files included.

**R3. Malware report (TV10), kind 1984 (NIP-56), plus its kind 1063 file event (NIP-94)**

```json
{
  "id": "<64 hex, computed: F>",
  "pubkey": "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9",
  "created_at": 1795867200,
  "kind": 1063,
  "tags": [
    ["url", "https://example.test/fixture/releases/download/1.0.0/fixture-1.0.0-windows.zip"],
    ["m", "application/zip"],
    ["x", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"]
  ],
  "content": "fixture 1.0.0 for Windows",
  "sig": "<128 hex, computed>"
}
```

```json
{
  "id": "<64 hex, computed>",
  "pubkey": "79be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798",
  "created_at": 1795867200,
  "kind": 1984,
  "tags": [
    ["x", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855", "malware"],
    ["e", "<F>", "malware"],
    ["p", "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9"]
  ],
  "content": "Windows Defender on the curator's PC flagged this file on 2026-11-27; looking into it.",
  "sig": "<128 hex, computed>"
}
```

- **Report tags.**
  - One `x` whose third element is `malware` or `other`.
  - One `e` naming the 1063 event, with the same type.
  - One `p` equal to the 1063 event's author.
  - An optional `expiration`. Nothing else: `server` is refused, because nosblox never fetches.
- **Required supporting event.** The named 1063 event must be in the same file, or already in the store.
  - Its envelope must pass. Its author can be any key.
  - Tags: `url` (HTTPS, never fetched), `m` and `x`; optional `ox` and `size`.
  - Its `x` must equal the report's `x`.
  - It produces no fact by itself and is stored beside the report.
- **Binding.** `x` must be pinned by the catalog, as for R1.
- **Effect.** A report is a dated observation, never a block and never a verdict.
- **Signers.** Only pinned `curator` keys are shown.

**R4. Build provenance (TV11), kind 1985**

```json
"tags": [
  ["L", "nosblox.trust"],
  ["l", "build-provenance", "nosblox.trust"],
  ["r", "https://example.test/fixture/releases/download/1.0.0/fixture-1.0.0-windows.zip"],
  ["x", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"],
  ["repo", "https://example.test/fixture"],
  ["commit", "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c"],
  ["workflow", ".github/workflows/release.yml"]
],
"content": ""
```

- `repo` is HTTPS, display only.
- `commit` is 40 or 64 lower-case hex.
- `workflow` is 1 to 256 characters, relative, with no `..`. It is display text only.
- Signers: `curator` or `verifier`.
- Meaning: the signer says the upstream's provenance names this workflow, repository and commit. nosblox did not check an upstream attestation itself; that is hub 4.1 item 6, which needs a new dependency.

**R5. Rebuilt and matched (TV11 reproducible-build evidence), kind 1985.** Same as R4, with `l` = `rebuilt-and-matched` and no `workflow` tag.

**Store and bundle file shape (`nosblox-curator-records/v1`).**

```json
{ "schema": "nosblox-curator-records/v1", "events": [ { "...event...": "" } ] }
```

- At most 1 MiB and 1,024 events.
- A regular file with link count 1; links are refused.
- No other input format is accepted. The player wraps a single event if needed.

#### 2.11.4 Where records come from

1. **Bundled: `registry/catalog/records.json`.** Optional; none ships today.
   - Read by `Catalog::load` on every load, beside `curators.json`.
   - Strict: any integrity failure, unknown key, unsupported record, positive-profile mismatch, verdict word, duplicate id, or revocation of a hash pinned by a release that is not `revoked` (the HX9 coherence rule, extended) gives `INVALID_CATALOG`.
   - Time-dependent checks never invalidate the catalog. They only hide positive facts at read time.
2. **Imported: `<data>/curator-records.json`.** Written only by `catalog import-records`.
3. **Every read checks the raw events again.** No derived "facts" file exists, so nothing in the data folder can produce "Reviewed by <curator>" without the curator's key.

#### 2.11.5 Read-time evaluation

`now` is a parameter. Tests inject it; the CLI passes the system clock. Duplicates are found by `id` across the bundle, the store and the input. They are kept once.

| Record | Accepted when | Ignored quietly when (reason id) |
|---|---|---|
| R2 revocation | it has the core of R2 | `unknown-key`, `role` |
| R1, R3, R4, R5 | the profile matches exactly; key active with the right role; hash pinned and `r` equal to its source URL; no verdict word; FORMAT_EPOCH (1793491200, 2026-11-01) ≤ `created_at` ≤ `now`+600; not expired | `unknown-key`, `retired-key`, `role`, `unsupported`, `profile`, `not-in-catalog`, `verdict-word`, `too-old`, `future`, `expired` |

**Ordering and replacement.**
- Per curator and hash, the latest review (and latest R4 or R5) is shown. Ties go to the lowest `id`, the NIP-01 rule.
- The result does not depend on import order.
- Revocations are a union; the badge shows the earliest.
- Reports: at most 8, newest first.
- NIP-09 deletions are not accepted in this slice (`unsupported`). When they are added later, one never lifts a revocation.

#### 2.11.6 Fail-closed and fail-quiet, per path

**Bundled file.** Any failure gives `INVALID_CATALOG`, as HX9 does today. Install and launch refuse; uninstall still works.

**Store, at every `check_hashes`.** These give `INVALID_CURATOR_RECORDS`, which refuses install, replay, approval and launch:
- the file is unreadable, over its bounds, the wrong schema, or a link;
- any event fails its envelope check.

This happens even when no catalog is bound, because the envelope check needs no pinned key. In `status --json` and `port-status --json` it shows as `blocklist: unreadable`, and the command does not fail. Recovery is deleting the file, which the message names. That also drops imported revocations, and the message says so.

**Input to `import-records`.**
- **All or nothing on integrity.** Any envelope failure refuses the whole file: `INVALID_CURATOR_RECORDS` with the event index and reason, and nothing is written.
- **A pinned curator's revocation with no usable `x`** also refuses the whole file, loudly, so a revocation is never silently dropped.
- **Policy outcomes are per record.** Unknown key, unsupported, not in the catalog, expired, retired and so on are skipped and listed, and the rest is imported. This lets a file that holds several curators' records import the pinned ones. It is a refinement of all-or-nothing, and the reason is that deletion is always open to an attacker offline, so refusing the whole file for policy outcomes protects nothing.

**How each kind of bad record behaves:**
- forged or tampered: refused (integrity);
- malformed: integrity refusal, or for a revocation, kept with warnings when its core holds;
- duplicated: stored once;
- older: shown only if it is the latest;
- future-dated: a revocation is honoured; a positive fact is hidden until its time.

#### 2.11.7 What a checked record changes

**Revocation.** `check_hashes` runs in this order: hash validation, bundled revocations (HX9 unsigned and bundled signed), imported records, local blocklist.
- The error is `REVOKED_HASH`: "SHA-256 <h> is revoked by curator <name> (<short key>) on <date>: <reason>. Install and launch are blocked; uninstall/restore remains available."
- Evidence: `blocklist: listed`, `level: blocked`.
- `updates --json` (HX14): `installed-pin-revoked`.

**Review.** "Reviewed by <curator name from curators.json>, <UTC date of created_at>", with the `read` list in the details.

**Report.** "Reported by <curator>, <date>". The type is shown as its NIP-56 id in code style, and the text as bounded untrusted text. Tone is notice. It never blocks.

**Provenance.** "Build provenance": "<signer> signed a record that says <workflow> in <repo> built this file at <commit>. It says how it was built, not whether it is harmless."

**Rebuild.** "Rebuilt and matched": "<signer> signed a record on <date> that says they rebuilt <commit> and got identical bytes. It says the bytes match that source, not what the code does."

**Evidence (2.4).** Two outcome sets gain one value each. The nine ids are unchanged and `level` is unchanged.
- `curator-attestation` gains `recorded`: "A curator review is recorded for every pinned file of this package". Worst first: `none`, `recorded`.
- `reproducible-build` gains `recorded`: "A signed record says a rebuild matched every pinned file". Worst first: `not-run`, `recorded`.
- Both are computed over the current pin's artifact hashes, by one function in core (`hub::record_outcomes`). That function feeds new members of `reports::EvidenceInput`.
- A package with no pinned artifact hash (BO2Rust) stays `none` and `not-run`.

#### 2.11.8 CLI

`check-records` and `import-records` are added to `RESERVED_IDS`. Both run after the data folder is resolved.

**`nosblox catalog check-records <file> [--json]`**
- Read-only, no lock. It needs the bound catalog for keys and pins.
- JSON: `{schema, file_state, events:[{index, id, kind, record, outcome, reason?, warnings[], sha256?, curator?, on?, already_imported}]}`.
  - `outcome` is `accepted`, `duplicate`, `skipped` or `invalid`.
  - `record` is `review`, `revocation`, `report`, `file-event`, `build-provenance`, `rebuilt-and-matched` or `unknown`.
- Exit 0 when the file was read. A file that cannot be read exits 1 with `INVALID_CURATOR_RECORDS`.
- Human output: one line per event, then the counts.

**`nosblox catalog import-records <file> [--yes] [--json]`**
- The same evaluation, then the summary, then the existing typed-YES confirmation. JSON without `--yes` gives `CONFIRMATION_REQUIRED` and writes nothing.
- Then, under `Engine::lock` (`BUSY` when it is held):
  - read the current store with the normal reader (an invalid store gives `INVALID_CURATOR_RECORDS`, and it is not changed);
  - append the accepted, non-duplicate events and their supporting 1063 events;
  - check the candidate bytes with the reader;
  - `util::atomic_write`;
  - reload.
- More than 1,024 events or 1 MiB gives `CURATOR_RECORDS_FULL`, and nothing changes.
- An input with no catalog bound gives `NO_CATALOG`.
- There is no removal command (revocation is terminal).

**Fixed texts.** They go in one table and are checked by VA17. None of them uses safe, clean, clear, verified, trusted, malware or virus. Proposed:
- question: "Import these curator records? A revocation in them blocks install and launch of that exact file on this PC; uninstall and restore stay available. Reviews and reports are dated records, not a promise."
- refused file: "This file holds a record nosblox cannot read or whose signature does not match. Nothing was imported. Ask the curator for an undamaged copy."

**`catalog show <id> --json` and `catalog list --json`.**
- These now read the store from `--data-dir` or the default data folder.
- Each artifact gains `records: {reviews[], revocations[], reports[], provenance[], rebuilds[]}`. Each item carries `source` (`bundled-signed` or `imported`), `event_id`, `curator`, `pubkey`, `on`, and the per-kind fields; revocations also carry `warnings`.
- A top-level `records_state: {bundled: "none"|"read", imported: "none"|"read"|"unreadable", error: null|code}`.
- An unreadable store never makes `show` fail.
- The HX9 members `review`, `revocation` and `installable` are unchanged.
- Human `show` adds one line per record and the line "Curator records on this PC could not be read: <code>" when needed.

**`inspect`.** Unchanged: records are not file analysis, and `catalog show` is the one place they appear.

#### 2.11.9 Desktop (minimal)

**Backend.** One read-only bridge command, `catalog_show(id)`, which runs `catalog show <id> --json`.
- The response is bounded to 256 KiB.
- At most 8 records per kind per artifact, and only hashes known to the package.
- Strings go through `untrustedText` and `<bdi>`; dates must be `YYYY-MM-DD`; unknown members are dropped.
- A revocation that cannot be projected still shows a blocking fact: "Revoked (details could not be shown)". This fails closed, like `blocklistFact`.

**Frontend.**
- `CheckInput.records` adds `ReportRecord`, `ProvenanceRecord` and `RebuildRecord`.
- `CheckKind` adds `report`, `provenance` and `rebuilt`, each with an icon in `CheckBadges.paths`.
- `checkTexts` adds the 2.11.7 strings, the closed `read` labels and `records.unreadable`.
- "How checks work" adds Revoked, Reported by, Build provenance and Rebuilt and matched.

No import UI is built.

#### 2.11.10 Crate placement (ADR 0016)

**Module.** A verify-only module, `crates/nosblox-core/src/curator.rs`, using:
- `secp256k1 = { version = "=0.30.0", default-features = false, features = ["alloc"] }`, already locked as `nostr` 0.45.5's dependency and present in the cargo cache;
- the existing `sha2` and `serde_json`.

APIs used: `Secp256k1::verification_only`, `XOnlyPublicKey::from_slice`, `schnorr::Signature::from_slice`, `verify_schnorr(&sig, &id_bytes, &pk)`. Tests sign with `Keypair::from_seckey_slice` and `sign_schnorr_with_aux_rand`.

**Lockfile.** `Cargo.lock` gains one dependency edge, nosblox-core to `secp256k1 0.30.0`. It gains no `[[package]]`, and the desktop lockfile does not change. If `cargo build --offline` needs anything that is not cached, stop: that is gate 1.

**C build.** `secp256k1-sys` builds C through `cc`. It already builds on both machines for `nosblox-social`.

**Why core.**
- The gate (`check_hashes`) and the CLI live in core.
- `nosblox-cli` depends on core only.
- architecture.md 4.2 puts "curator attestations, revocation" in the `trust` subsystem.

**Rejected alternatives:**
- verify in `nosblox-social` and write a facts file: the CLI cannot reach it, a facts file can be planted, and it adds a second writer of the data folder;
- the `nostr` crate in core: it brings relay and identity types into core;
- hand-written Schnorr;
- `k256`: a new package, so gate 1.

**Later.** A relay fetch would live in `nosblox-social` and hand raw events to the import path. Core would still do the checking.

#### 2.11.11 Acceptance

One test binary per bound catalog, because of the `BUNDLED_CATALOG` OnceLock. Each row names the mutation that must make it fail.

| Row | Check | Mutation check |
|---|---|---|
| VA34 | **Envelope.** Positive: each profile R1 to R5 and the 1063 event pass. Negative controls, each rejected on its own:<br>• a tampered tag or content with the original `id` and `sig`;<br>• a random `sig`;<br>• a valid signature by key 3;<br>• kind 1 with R1's tags;<br>• `x` with 63 characters, upper-case hex or non-hex;<br>• upper-case `id`;<br>• an extra member or a duplicate member;<br>• a float `created_at`;<br>• a control or bidi character;<br>• over-bound tags or content. | Remove the id recompute (tampered tag passes); remove signature verification (random sig passes); remove the key pin (key 3 accepted); remove the kind check; remove the hash format check. |
| VA35 | **Conformance.** Core and `nostr` 0.45.5 agree on the `id` and signature of 12 deterministic vectors (unicode, quotes, backslash, `/`, emoji, non-BMP, empty strings) and reject 4 bad ones. The vectors live in `crates/nosblox-social/tests/data/curator-vectors.json`: social `tests/curator_vectors.rs` uses `Event::from_json` with `verify` and `EventId::compute`; core regenerates the file and compares bytes. BIP-340 vectors 0 to 3 and one failing vector are taken from the cached `secp256k1-sys-0.10.1/.../schnorrsig/tests_impl.h`. | Pretty-print the serialization; sign with null aux (vector 0 no longer reproduces). |
| VA36 | **Trust root.** Each `curators.json` defect gives `INVALID_CATALOG`. A missing file makes every record `unknown-key`. The shipped repository has no fixture key. Each case of the policy below is tested. | Drop the role check; filter revocations by `retired`; let an unknown key block. |
| VA37 | **Positive policy.** Each rejection is tested once: `not-in-catalog`, `r` not equal to the source URL, `verdict-word` in the content, a self-declared field (`["trusted","true"]` tag, `["l","safe","nosblox.trust"]`), `future` (`now`+601), `expired`, `too-old`. The `now`+600 boundary is accepted. | Remove each check in turn. |
| VA38 | **Duplicates and order.** The same file imported twice changes nothing on the second run. A shuffled import order gives byte-identical `catalog show` output. An older review imported after a newer one leaves the newer one shown. Ties go to the lowest id. | "Last imported wins"; drop dedupe (store count). |
| VA39 | **Revocation fail-closed.** A revocation with extra tags, `expiration` or no reason still blocks and carries its warnings. A pinned-curator revocation with a bad `x` refuses the whole file. A file with one integrity failure writes nothing. A tampered store byte gives `INVALID_CURATOR_RECORDS` on install, approval and launch, and `blocklist: unreadable` in `status --json`. | Skip invalid events; honour `expiration`; per-record integrity. |
| VA40 | **Gate and uninstall.** A deployed passthrough fixture: an imported revocation makes install, replay, approval and launch fail with `REVOKED_HASH`; uninstall restores exactly to the baseline listing; repair-rollback works. The same holds with a tampered store. **Windows only**, because passthrough deployment is Windows-only. | Remove the hook from `check_hashes`; make uninstall read the store. |
| VA41 | **Gate on both platforms.** A port fixture whose output hash is revoked in the store: `prepare` and `launch` refuse, `remove` and `stop` work. A pinned-release fixture: `release play` refuses, `release remove` works. `TrustStore::check_hashes` unit tests. | As VA40. |
| VA42 | **CLI.** `check-records` writes nothing (data-folder listing identical before and after). `import-records`: confirmation, `--json` without `--yes`, `BUSY`, `CURATOR_RECORDS_FULL` (file byte-identical afterwards), link refusal (a junction on Windows, a symlink on Unix), link count 1 after the write. `catalog show` and `list` members and `records_state`. `updates` gives `installed-pin-revoked`. The evidence outcomes `recorded`; `level` never `reviewed`. VA17 over the new tables. Reserved ids. | Drop the reader check of the candidate bytes; compute `level` from records. |
| VA43 | **Bundled `records.json`.** The coherence rule, strictness, and the repository test over `registry/catalog`. | Allow a listed release with a revoked hash. |
| VA44 | **Desktop.** The projection bounds, the fail-closed unprojectable revocation, the new facts and texts, the VA17 word test. Backend tests use a stand-in CLI or the mock. | Drop the fail-closed branch. |

**Source scans:**
- no `sign_schnorr`, `Keypair` or `SecretKey` in `crates/nosblox-core/src/`;
- no `std::net` in `curator.rs`;
- `nostr` appears in neither core's nor the CLI's `Cargo.toml`.

**Platforms.** All rows except VA40 run on macOS and Windows.
- Use `now` injection; take output names from the loaded package.
- Use the platform's link primitive.
- Core and CLI suites have historically needed Windows. New tests must not depend on that: no SkyCraft deployment outside VA40, and no Windows paths.

#### 2.11.12 Risk and review

- **high_risk:**
  - the verifier (`curator.rs`);
  - its hook in `TrustStore::check_hashes`;
  - the store reader and writer;
  - the `Catalog::load` changes (a bad file blocks everything).

  The TV6 precedent applies: this is the install and launch gate.
- **standard:** the view members, `updates`, the evidence outcomes, the CLI text, the desktop bridge and UI, and the docs.
- **Review budget:**
  - one independent review of the high_risk parts, including an adversarial pass on forgery, serialization, fail-open paths and the uninstall path;
  - one review of the standard parts;
  - one fix round;
  - one coordinator recheck on Mac and Windows.

  Open findings go to the backlog and are not looped.

#### 2.11.13 Still missing after the slice (backlog text)

**HX15** — done (fixtures) for the local slice. Missing:
- relay fetch and publish (needs Emma to lift "no online revocation"; it would belong to `nosblox-social`);
- Emma's real curator key, from her own source;
- a way for her to sign records (her own tool, or a typed signing operation in `nosblox-social`);
- any real record;
- following extra curators;
- NIP-09 deletions;
- signed revocation of a source-built port by commit (HX9's `release.revocation` covers shipped data);
- desktop import.

**TV10.** Missing:
- relay fetch (still "no online revocation");
- NIP-94 kind 1063 events for any pinned file;
- reports from players or friends (the social plane, and an anti-brigading policy per architecture 4.11 layer 7);
- creator-signed revocations (no creator Nostr keys exist);
- report types other than `malware` and `other`.

**TV11.** Missing:
- a verifier service and its key;
- a second curator;
- nosblox's own check of an upstream attestation (Sigstore or GitHub: a new dependency and an ADR);
- nosblox's own rebuild-and-compare (4.1 item 7);
- any level change from records.

---

#### 2.11.14 Lines to change (current text, then proposed text)

**AGENTS.md "Manifest and admission"**
- Current: "Relay traffic and Nostr keys belong to `nosblox-social` only, never to manifests or deploy."
- Proposed: "Relay traffic and Nostr secret keys belong to `nosblox-social` only, never to manifests or deploy. Core may check a curator record's signature against a public key pinned in `registry/catalog/curators.json`, offline (verification-and-tips.md 2.11, ADR 0016); it never signs, holds a secret key or contacts a relay."

**AGENTS.md**
- Current: "Check the local blocklist before install/replay and every launch."
- Proposed: "Check the local blocklist, the catalog's bundled revocations and checked curator revocation records (verification-and-tips.md 2.11) before install/replay and every launch."

**AGENTS.md** — add after "...with the creator's official source with Emma's approval.":
- Proposed: "A curator key is added to `registry/catalog/curators.json` only from the curator's own source with Emma's approval; tests use synthetic keys."

**AGENTS.md** — add after "Approvals are consent, never malware-free verdicts." (this needs Emma's confirmation, see D7a):
- Proposed: "A curator record names an exact hash, a date and a curator whose key the catalog pins; it is not a self-declared claim and never overrides consent or the blocklist."

**AGENTS.md Work Mode**
- Current: "...and for zap tips, because they sign with the player's identity and contact third-party hosts (verification-and-tips.md section 5); standard for the other milestone work."
- Proposed: insert before "; standard": ", and for the curator-record verifier and its place in the install and launch gate (verification-and-tips.md 2.11)".

**AGENTS.md "Current state"** — a new paragraph naming this slice and stating that it approves no gate. No change to "No antivirus scan or online revocation" or to the dependency line (ADR 0016 is its justification).

**verification-and-tips.md 1.1** (hx-wave)
- Current: "Core (`nosblox-core`) stays network-free and never holds Nostr keys."
- Proposed: "Core (`nosblox-core`) stays network-free and never holds a Nostr secret key; it checks curator-record signatures against public keys pinned in the catalog (2.11, ADR 0016) and nothing else."

**Status bullet** (hx-wave)
- Current: "The rows of 2.8 (TV6, TV7, TV9 to TV11, TV13) are not built."
- Proposed: "The rows of 2.8 TV6, TV7, TV9 and TV13 are not built; TV10 and TV11 have their local slice (2.11)."

**2.4 table rows** (hx-wave)
- `blocklist`:
  - Current: `"Your own blocklist" | listed "On your own blocklist"; unreadable ... "Your blocklist file could not be read"`.
  - Proposed: `"Your blocklist and revocations" | listed "On your own blocklist or revoked"; unreadable "Your blocklist or the curator records could not be read"`.
- `reproducible-build`: add `recorded`.
- `curator-attestation`: add `recorded` (texts in 2.11.7).

**2.4 level paragraph**
- Current: "nosblox has no antivirus, dependency, rebuild or reviewer evidence yet, so `scanned`, `source-matched` and `reviewed` cannot be reached."
- Proposed: "Curator and rebuild records (2.11) are shown as named checks and never change the level, so `scanned`, `source-matched` and `reviewed` cannot be reached."

**2.8 TV10 and TV11 "Why later" cells** — replace with "Local slice built (2.11); missing: <2.11.13>".

**Sections 4, 5, 6, 7 and 8** — add:
- the secp256k1 bullet;
- the risk bullet and the files rows;
- VA34 to VA44;
- the amended-lines list;
- the Emma items.

**hub-redesign.md 3.2** (hx-wave) — after "Later (D7): ... never a default trust grant.", add: "**Local slice (HX15):** signed records from a bundled file and a local import, checked offline in core against `curators.json`; no relay (verification-and-tips.md 2.11)."

**hub-redesign.md 4.4**
- "Build provenance" current: "A signed attestation says <workflow> in <repo> built this at <commit>. It says how it was built, not whether it is harmless."
  - Proposed: "<signer> signed a record that says <workflow> in <repo> built this at <commit>. It says how it was built, not whether it is harmless."
- "Rebuilt and matched" current: "Rebuilt from <commit> on <date> with identical bytes."
  - Proposed: keep it for nosblox's own rebuild, and add "(from a record) <signer> signed a record on <date> that says they rebuilt <commit> and got identical bytes."
- New row: "Reported by <curator>, <date> | A curator's report about this exact file. An observation, not a verdict; it does not block install, a revocation does."

**hub-redesign.md 4.4 "Reviewed by"** — optional:
- Current: "A person read the scripts and capability report for this exact file."
- Proposed: "A person looked at this exact file and recorded what they read." This is because `read` varies.

**Section 8, row HX15** — set to "local slice specified".

**Desktop strings**
- `reports.ts` lines 122 to 125: the blocklist names and outcomes, as in 2.4 above.
- `blockedNotice` current: "A file of this build is on your own blocklist. It cannot be approved or run while it is listed."
  - Proposed: "A file of this build is on your own blocklist or revoked. It cannot be approved or run."
- `checkFacts.ts`: `blocklist.listed.label` and `blocklist.listed.description`, the same way.

**registry/catalog/README.md**
- Layout: add `curators.json` and `records.json`.
- "Nothing else is allowed" sentence: add both names.
- Add the rules from 2.11.2 to 2.11.4.

**ADR 0006** — a dated amendment note: offline signed curator records (ADR 0016); its rules stay.

**architecture.md 4.11 layer 6 (contradiction to report)** — it says curators are "user-editable", that records carry "each check's result (pass, fail, not-run), report hashes, reviewer, date and expiry", and that they cover "one exact release and its artifact hashes". The slice instead has:
- a pinned list only;
- HX9's `read` items, with no pass or fail;
- one hash per event.

Either amend the line or record that the slice deliberately follows D0 and D7a.

**.gitignore** — no change needed in the slice. Vectors go in `crates/nosblox-social/tests/data/*.json`, which is already allowed. Add `!registry/catalog/curators.json` and `!registry/catalog/records.json` together with the first real file.

---

#### 2.11.15 Decisions

1. **Kinds:** NIP-32 1985 (`reviewed`, `revoked`, `build-provenance`, `rebuilt-and-matched`) and NIP-56 1984 with a required NIP-94 1063 event. No new kind; NIP-78 and NIP-85 are rejected.
2. **Target:** `r` = the pinned `source_url`, with the hash in `x`. The `e`-to-1063 target comes later, once 1063 events exist.
3. **Namespace:** `nosblox.trust`, as architecture.md already names it.
4. **Where checking happens:** in core, on the already-locked `secp256k1` 0.30.0, plus ADR 0016. No new package.
5. **Checked on every read:** the raw events, every time. No facts file.
6. **Entry points:** an optional bundled `records.json` (none shipped) and `import-records`. No removal command.
7. **Import:** all or nothing on integrity; per record on policy.
8. **Revocations:** honoured for any hash; terminal; still honoured from retired keys; only the `curator` role blocks.
9. **Positive facts:** strict profiles, catalog-bound, active keys only, time-bounded.
10. **Level:** unchanged. Two evidence outcomes are added (`recorded`).
11. **Commands:** `check-records` (rather than `verify-records`, because VA17 bans "verified" in output) and `import-records`. `inspect` is unchanged.
12. **Desktop:** a read-only `catalog_show` bridge and the badges. No import UI.

#### 2.11.16 Only Emma can decide

- Her curator key, from her own source. Is it her player npub or a separate key? I recommend a separate key.
- How she signs records.
- The final `L` namespace.
- Whether the D7a reading extends to signed records (D7a itself says it needs her confirmation).
- Lifting "no online revocation" for relay fetch.
- Whether a record may ever raise a level.
- Whether reports from friends are ever shown.
- Whether a verifier service and a second curator exist.

#### 2.11.17 Files by crate

- **nosblox-core:**
  - `Cargo.toml` (secp256k1);
  - new `src/curator.rs`;
  - `src/hub.rs` (load `curators.json` and `records.json`, `RESERVED_IDS`, views, `updates`, `record_outcomes`);
  - `src/trust.rs` (`check_hashes` hook);
  - `src/reports.rs` (`EvidenceInput`);
  - `src/lib.rs`;
  - tests: new `tests/curator_records.rs`, `tests/curator_gate.rs` (its own binary), `tests/curator_support.rs`, plus updates to `tests/hub.rs`.
- **nosblox-cli:**
  - `src/hub.rs` (new subcommands, `show` with the data folder);
  - `src/main.rs` (ordering);
  - `src/reports.rs` (evidence inputs);
  - `tests/hub_cli.rs` and a new `tests/curator_cli.rs`.
- **nosblox-social:** test-only: `tests/curator_vectors.rs` and `tests/data/curator-vectors.json`.
- **Desktop:**
  - `apps/desktop/src-tauri/src/bridge.rs` (`catalog_show`) and its tests, plus `main.rs` registration;
  - `apps/desktop/src/components/checks/checkFacts.ts` and `CheckBadges.tsx`;
  - `src/api/reports.ts` and `src/api/types.ts`, the mock and fixtures;
  - tests.
- **Data and docs:**
  - `registry/catalog/README.md`;
  - `docs/adr/0016-curator-records.md`;
  - `docs/adr/0006-payment-and-trust-boundaries.md`;
  - `docs/design/verification-and-tips.md`, `docs/design/hub-redesign.md`, optionally `docs/design/architecture.md`;
  - `AGENTS.md` and `docs/backlog.md`.

**Mac note.** Every new test is designed to run on macOS and Windows. Only VA40 (the passthrough uninstall round trip) is Windows-only. secp256k1-sys already compiles on the Mac for nosblox-social.

## 3. Zap tips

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
   nosblox reads each recipient's newest kind 0 from the relays the service reads
   from, discovery relays included (on demand, under the tip profile rules below; the
   profile cache is only read, never written). It makes no HTTP request and no DNS
   lookup. It takes `lud16` or else `lud06`, applies the 3.4 syntax rules and the 3.3
   URL and host rules offline, and returns per recipient: name, full npub, role,
   weight, Lightning address and provider domain (the `lud16` domain, or the host of
   the decoded `lud06` URL). The dialog lists every distinct provider domain with the
   fixed sentence "Continuing contacts <provider domain>. It will see your IP
   address." and a Continue button. This applies in private-only mode too.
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
   shown. The first invoice request, failed or not, fixes the review (3.9), so from
   then on the dialog has no Back: it offers Confirm again, or Cancel.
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
  2,048 bytes of visible ASCII and is parsed once. Scheme `https` only, written
  `https://` in lower case. No userinfo and no fragment. Port absent or 443. The
  parsed host is the only host resolved, validated, connected to and used as the TLS
  server name. The request target, with the query nosblox appends, is at most 16 KiB.
- Host. A DNS name: lower-cased, one trailing dot removed, at most 253 bytes, at least
  two labels of ASCII letters, digits and hyphens, no label starting or ending with a
  hyphen, the last label starting with a letter. No IP literal, no `localhost`, no
  single-label name, no name ending in `.local`, `.localhost`, `.internal`, `.lan`,
  `.home.arpa` or `.onion`.
- Addresses. Resolve the name, then refuse unless **every** returned address is public
  unicast. Refused IPv4 ranges: unspecified, loopback, RFC 1918, link-local, CGNAT
  `100.64.0.0/10`, `0.0.0.0/8`, `192.0.0.0/24`, `192.0.2.0/24`, `198.18.0.0/15`,
  `198.51.100.0/24`, `203.0.113.0/24`, multicast, `240.0.0.0/4`, broadcast. IPv6 is an
  allowlist: an address is accepted only inside `2000::/3` and outside `2001::/23`,
  `2001:db8::/32` and `2002::/16`. Every other IPv6 address is refused, including
  `::`, `::1`, `fc00::/7`, `fe80::/10`, `ff00::/8`, `64:ff9b::/96` and IPv4-mapped
  addresses.
- Connect to a validated address (the name is never resolved a second time), then TLS
  with the host as server name, the bundled web roots and the `ring` provider already
  in use. When the name has several addresses, at most four are tried one after
  another. IPv4 and IPv6 addresses take turns, starting with the family of the
  resolver's first answer, each family in resolver order, so a family that does not
  answer cannot use up every attempt. Each attempt covers the TCP connect and the TLS
  handshake. The attempts end at most 4 seconds after the request began (the connect
  budget): what the lookup left of those 4 seconds is split equally between the
  attempts. One address may use all of it; two get 2 seconds each, three 1.33 seconds
  and four 1 second. That leaves at least one second of the deadline below for the
  request and the reply. The lookup itself is bounded only by that deadline.
- TLS 1.3 only (section 4), HTTP/1.1 by ALPN, no session resumption, no client
  certificate. A host that is not a DNS name is refused before the TCP connect. A
  provider without TLS 1.3 fails with `ZAP_PROVIDER_UNREACHABLE`.
- One function builds the TLS client config and takes the root store as its only
  parameter; production passes the bundled web roots. `nosblox-social` contains no
  `dangerous()` call and no custom certificate verifier.
- One `GET`, `Connection: close`, `Accept: application/json`, a fixed generic
  `User-Agent`, no `Accept-Encoding`. No cookies, no redirects (any 3xx is an error),
  status 200 only. A response with a `Content-Encoding` other than `identity` is
  refused. A reply must carry exactly one of `Content-Length` and
  `Transfer-Encoding: chunked`; a body ended only by the connection closing, and a
  chunk extension, are refused. At most 64 header lines.
- One 5-second deadline covers resolve, connect, TLS, headers and body. Headers at
  most 8 KiB, decoded body at most 64 KiB (`Content-Length` or chunked), at most 80 KiB
  read from the socket in total, a chunk-size line at most 32 bytes; then the
  connection is dropped.
- The same policy applies to the callback host, which may differ from the first host.
- Test seam. The client is behind small traits so tests can substitute a loopback
  plain-TCP dialer, a fake resolver and a fixed clock, and can accept a test-network
  invoice (3.6). These four parts are constructor arguments of the zap client and
  nothing else.
  - `ZapClient::production()` takes none of them and hard-codes the TLS dialer, the
    system resolver, the system clock and mainnet.
  - `ZapClient::for_build()` is what the service uses. It is `production()` in every
    build made without the cargo feature `zap-lab`, which is off by default. A build
    made with that feature gets the regtest lab client instead (3.15): regtest invoices
    only, one fixed name on this PC only, the lab's own CA as the only root. The choice
    is made when the program is compiled, never when it runs.
  - `ZapClient::with_test_parts(..)` is `#[doc(hidden)] pub`, because the tests in
    `crates/nosblox-social/tests` and the desktop's `*_tests.rs` are outside the crate
    and cannot reach its `#[cfg(test)]` items. The loopback dialer and the fake
    resolver are defined only in test code.
  - The test dialer for other roots is `TlsDialer::with_test_roots(roots)`. It takes a
    root store, never a `ClientConfig`, so every dialer's configuration comes from
    the one function above.
  - The service's test constructor is
    `SocialService::start_with_zap_client(config, identity, auth, client)`, also
    `#[doc(hidden)]`. `start` and `start_with` always pass `ZapClient::for_build()`.
  - The parts are not `SocialConfig` fields. `allow_loopback_ws`, every `NOSBLOX_*`
    variable and `cfg!(debug_assertions)` never reach the zap client of a normal build.
    (`allow_loopback_ws` is set from an environment variable in debug builds, and the
    Mac app in use is a debug build, so it must not reach here.) A lab build reads one
    variable, `NOSBLOX_ZAP_LAB_DIR`, in `zap_lab.rs` only: it names the folder of the
    lab CA file and can select nothing else.
  - `SocialHub::from_env` and `from_config` always use `ZapClient::for_build()`.
    Desktop tests install a test client only through the `#[cfg(test)]` hub
    constructor `from_loaded_with_zap_client`.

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
  is refused. The string must be the canonical Bech32 encoding of its URL: encoding
  the decoded URL again must give the same string. A `lud16` that is present and
  refused never falls back to `lud06`.
- The response (LUD-06 step 3) must be a JSON object with `tag` equal to `payRequest`,
  a `callback` URL that passes 3.3, `minSendable` and `maxSendable` as JSON integers
  that fit u64, in millisatoshi, with `1 <= minSendable <= maxSendable`, and `metadata`
  as a string of at most 8 KiB. `commentAllowed` (LUD-12) is a number, 0 when absent.
- An error reply is `{"status": "ERROR", "reason": ...}` (LUD-06). The reason is remote
  text: it is not shown; the player sees a fixed message (`ZAP_PROVIDER_ERROR`).
- Zap support (NIP-57, `../nips/57.md` line 15): `allowsNostr` is `true` and
  `nostrPubkey` is a 32-byte hex public key (either case) that is a point on the
  curve. Otherwise only a private tip is offered.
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

- Kind 9734, never published to a relay. Tags, in this order: one `relays` tag,
  `amount` (millisatoshi, as a string), `lnurl` (the pay URL, bech32-encoded with
  prefix `lnurl`) and exactly one `p` (the recipient). `content` is the comment. No
  `e`, `a`, `k` or `P` tag (57.md contradicts itself on `P`; it is never sent). So the
  public record names no package.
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

The reply must be a JSON object with a string `pr`. The invoice is parsed, and its
signature verified, by the `lightning-invoice` crate (section 4); nosblox adds the
checks below. The checker takes `now` and the accepted network as parameters. Before
anything is shown (architecture 4.10; BOLT 11 pinned 2026-11-14 from
`https://github.com/lightning/bolts/blob/master/11-payment-encoding.md`):

1. At most 4,096 characters of ASCII (a nosblox pre-check, applied before the parser
   runs), Bech32 checksum (not Bech32m). Mixed case is refused. An
   all-uppercase string is lower-cased once, and only the lower-case form is kept,
   compared and shown. The network is read from the parsed human-readable part, never
   by a string-prefix test: it must be `lnbc` followed by the amount, so the currency
   is exactly `bc` (mainnet). `lnbcrt`, `lntb`, `lntbs` and every other currency are
   refused. A test network is accepted only by a client built with `with_test_parts`
   (3.3), or by the lab client of a `zap-lab` build, which accepts `bcrt` alone and
   refuses `bc` (3.15); the production client accepts `bc` alone.
2. The signature is valid: against the `n` field when present, otherwise by public-key
   recovery (BOLT 11 reader rules). The crate also requires a payment secret.
3. An amount is present and equals the requested millisatoshi exactly, whatever
   multiplier it is written with. The crate refuses an amount that is not a whole
   number of millisatoshi.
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
used only with an injected `now`.

### 3.7 Receipt (ZT5)

The watch:

- Filter. nosblox subscribes on each relay in the request's `relays` tag with
  `kinds=[9735]`, `authors=[nostrPubkey]`, `#p=[recipient]`, `since` = (the earlier of
  the zap request `created_at` and the verified invoice timestamp) minus 600 s, and no
  `limit`.
- Start. The watch starts when the invoice passes 3.6, before `zap_prepare` returns
  it. A relay that fails to subscribe leaves the watch and never delays or fails
  `zap_prepare`.
- Both zap modes watch on a relay client built for that one invoice, without keys,
  limited to the relays named in the request and shut down when the watch ends. It
  never answers NIP-42 AUTH and sends no filter that names the owner's key. A relay
  that demands sign-in leaves the watch.
- Public zap: the watch reads exactly the URLs it put in `relays`, all of them the
  player's own relays. Because the watch has no keys, a relay of the player's that
  demands sign-in never delivers a public receipt.
- Anonymous zap: the relays still see the player's IP address; the disclosure says so
  (3.10).
- Caps. Each relay has its own stream and its own cap of 50 delivered events
  (duplicates count). Every received event is re-matched against the filter locally,
  the `p` tag and `since` included; one that fails is ignored and still counts. A
  relay that reaches its cap, closes or fails leaves the watch; the others continue.
  There is no shared cap. The watch client reads at most 20 relay messages per second
  from one connection.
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
the oldest) and 1 MiB, atomic write, closed schema. The file is
`{ version: 1, owner, entries[] }`; an entry has `time`, `targetKind`, `recipient`,
`amountSat`, `mode`, `providerDomain`, `paymentHash` and `state`. No invoice string,
no comment, no secret. Local only. Removed with the identity: the desktop's
`identity_remove` deletes the file.

- One entry per invoice shown, in every mode. Every mode stores the recipient, the
  provider domain and the payment hash. Whether anonymous and private entries should
  store less is open for Emma (section 8).
- `state` is the 3.7 set. History never shows `waiting`: the last state of a watch is
  written when the watch ends, and a `waiting` entry found on load is read as
  `watch-ended`. That last write is best effort and is not tried again. When it fails
  or is skipped (below), the entry stays `waiting` in the file, and a `receipt-seen`
  that could not be written is lost. `receipt-seen` is final.
- The store takes `payment_hash` (64 hex) and `state` as caller inputs. A recipient
  must be a point on the curve. The store has no lock of its own: the flow makes its
  writes one at a time.
- An invoice whose history entry cannot be written is not shown. The error is
  `ZAP_HISTORY_FAILED` with a fixed sentence, never the operating system's text:
  "Your tip history could not be saved, so no invoice is shown. Try again." The
  provider has made the invoice by then; it is dropped unseen. The session stays
  open, so Confirm can be pressed again, and the failed request counts toward the
  limit of 3 (3.9).
- A history file that was read and whose content cannot be used (corrupt, over 1 MiB,
  or another identity's) is replaced by the next entry, so a damaged file never
  stands in the way of a tip. A file that is there and cannot be opened or read (in
  use by another program, no access, a disk error) is different: it may be whole, so
  it is never taken for an empty history and never replaced. Recording then fails
  with `ZAP_HISTORY_FAILED`, a state update fails with the same code ("Your tip
  history could not be updated."; no caller shows it), and the list in Settings shows
  a fixed sentence under the existing code `IO`.
- Shutdown. Once the service has begun to shut down, no invoice is recorded: the
  request answers `ZAP_SESSION_EXPIRED`. Shutdown ends the session, which writes the
  last state of its watches, then waits for a history write that is in progress, so
  it can take as long as a slow write. After it nothing is written to the history, so
  the file cannot come back after the identity was removed. A watch that ends only
  after shutdown writes nothing; its entry stays `waiting` in the file.

### 3.9 Desktop backend (ZT7)

Commands on the social hub; the window never sees a key and supplies no URL:

| Command | Input | Output |
|---|---|---|
| `zap_open` | one argument `target`: `{ kind: "contact", pubkey }` or `{ kind: "package", packageId }` | `{ sessionId, recipients[] }`; each recipient: `pubkey`, `npub`, `name`, `role`, `weight`, `address`, `providerDomain`. `name` may be null; a contact has `role` null and `weight` 1. No HTTP request and no DNS lookup |
| `zap_resolve` | `{ sessionId }` | `{ recipients[], modes[] }`; each recipient: `canZap`, `minSat`, `maxSat`, `commentMax`, `callbackDomain`. Makes the pay-request GETs |
| `zap_review` | `{ sessionId, totalSat, comment, mode }` | `{ shares: [{ recipientIndex, amountSat }] }`. No network |
| `zap_prepare` | `{ sessionId, recipientIndex }` | `{ zapId, amountSat, invoice, qr: { size, rows[] } or null, expiresAt, receiptExpected }` |
| `zap_open_wallet` | `{ zapId }` | nothing; opens `lightning:<invoice>` from the backend-held invoice |
| `zap_status` | `{ zapId }` | `{ state }`, one of the 3.7 states |
| `zap_close` | `{ sessionId }` | nothing; stops the watches |
| `zap_history` | none | an array of the entries of 3.8; an empty array when there is no identity |

- One open session at a time. Every `zap_open` ends the earlier session first, also
  when the new open is then refused. When two opens overlap, the older one loses: it
  returns `ZAP_SESSION_EXPIRED` and never replaces the session of the open that
  started after it. A session ends after 15 minutes, on close, when the relay list is
  saved, or when the identity changes (`ZAP_SESSION_EXPIRED`). An identity change
  stops the service, which ends the session. A command without a live session returns
  the same code, and so does a session or zap id that is not 32 lower-case hex.
- Only `zap_open` and `zap_history` start the social service. The other commands
  answer `ZAP_SESSION_EXPIRED` when none runs. `zap_open` with no identity returns
  the existing `IDENTITY_MISSING`.
- A contact target must be in the follow list (`ZAP_TARGET_REFUSED` otherwise; the
  same for a key that is not a point on the curve). A package target's recipients are
  read by the backend, never supplied by the window (3.12).
- `zap_resolve` contacts providers at most 3 times per session; one more call ends the
  session with `ZAP_SESSION_EXPIRED`. A session that is already resolved returns its
  ranges again without a request.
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
    identity that cannot sign, a mode word the backend does not know);
  - `comment` is at most 280 characters and, for a private tip, at most every
    recipient's `commentMax` (`ZAP_COMMENT_TOO_LONG`).

  On success it fixes total, comment, mode and shares for the session. It may be
  called again only until the first `zap_prepare`: that call, failed or not, fixes the
  review, and a later `zap_review` is `ZAP_NOT_REVIEWED`.
- `zap_prepare` uses the fixed values only: the window cannot change an amount, a mode
  or a comment there. It accepts only the next recipient that has no invoice yet; an
  invoice that was shown cannot be asked for again. At most 3 `zap_prepare` calls per
  recipient per session, failed ones included (`ZAP_PREPARE_LIMIT`). An invoice whose
  history entry cannot be written is not returned (`ZAP_HISTORY_FAILED`, 3.8).
- Numbers from the window are narrowed before the flow sees them: a total that is not
  a whole number in range is `ZAP_AMOUNT_RANGE`, a bad recipient index is
  `ZAP_NOT_REVIEWED`.
- `zap_open_wallet` takes its opener as a parameter internally, and its invoice from
  the backend-held one (`SocialService::zap_wallet_invoice(zapId)`), never from the
  window. It refuses an expired invoice (`ZAP_INVOICE_EXPIRED`). The whole
  `lightning:<invoice>` string is checked in the hub and again at the sink: the
  invoice is lower-case letters and digits only, `lnbc` followed by a digit (the
  parsed-currency rule of 3.6), at most 4,096 characters, and nothing else follows.
- The sink is an admission function in `admit.rs` beside `open_in_browser`
  (`wallet_uri`, `open_wallet`): `ShellExecuteW` on Windows, `/usr/bin/open` with the
  one argument on macOS, no shell. A refused string and a sink failure both return
  `ZAP_OPEN_FAILED` with the fixed text "No wallet app opened. Scan the QR code or
  copy the invoice." The browser error texts are not reused. A successful call does
  not prove a wallet opened; QR and Copy stay on screen.
- Network steps hold neither the hub's identity lock nor a service lock, and closing a
  session never waits for a step. A step whose session was closed, replaced or expired
  while it was on the network returns `ZAP_SESSION_EXPIRED` and shows nothing.
- QR: the backend encodes the upper-cased invoice at error-correction level L and
  returns `{ size, rows[] }`, rows of `0` and `1` characters with no quiet zone.
  `null` when the invoice does not fit; copy and handoff remain.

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
- Before Continue the dialog shows "nosblox has contacted no Lightning provider yet.
  Check who gets this tip and where it goes." Once Continue is pressed, also while the
  request is out and after a refused Continue, it shows only "Check who gets this tip
  and where it goes." with the fixed error text: a provider may have been contacted
  by then.
- The review step offers Back only until the first `zap_prepare` request (3.9: the
  review is fixed from then on). While that request is out and after it is refused,
  the step offers "Confirm and get invoice", which asks again for the same recipient,
  and Cancel, which closes the dialog and stays enabled while the request is out.
- Choosing a mode whose comment limit is 0 clears the comment typed so far, without a
  notice. The comment box is off only when the limit is 0.
- An `open` result that arrives after its dialog closed is closed at once and never
  shown. While an invoice is on screen the dialog asks `zap_status` every 3 seconds;
  when that returns `ZAP_SESSION_EXPIRED` it shows the `watch-ended` text and stops
  asking.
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
- History is in Settings, titled "Invoices shown". No row says "paid" or "sent". Only
  `receipt-seen` rows add "Receipt reported by the provider".
- Every string that comes from a profile or a provider (name, Lightning address,
  provider domain, callback domain) is untrusted text: rendered through `visibleText`
  or `boundedText` and `<bdi>`.
- Copy uses `navigator.clipboard` in the tip dialog only, with the select-to-copy
  fallback; the source scan in `tests/security.test.mjs` is widened to that one file.
- The QR is drawn as SVG shapes from the matrix (the CSP forbids inline styles), black
  on white whatever the theme, 280 px wide, with a quiet zone, `role="img"`, and the
  invoice as selectable text beside it.
- Tests: `zapTips` is among the mocked flags in `tests/untrusted-text.test.ts` and
  `tests/invite-ui.test.ts`. A real-mode case in `tests/production-ui.test.ts` checks
  that the Header has no "Tip payments" entry and `modal: 'tip'` renders no dialog
  while `features.zapTips` is true.

### 3.11 Not checked by fixtures

The TLS handshake to a real provider, a real wallet scanning the QR, and a real
`lightning:` handler are not covered by fixtures. ZA2b covers the production TLS
configuration against a synthetic CA only: a handshake against the bundled web roots
needs a real host and has never run, and a TLS 1.2 refusal cannot be staged because
no TLS 1.2 server can be built with that feature off. Through the desktop backend only
the private tip is tested; public and anonymous zaps are tested in `nosblox-social`.
The first real tip is Emma's (row ZT10), with a small amount, after everything else is
reviewed: one tip to a friend whose provider supports zaps, by QR. The regtest lab
(3.15) runs a real invoice, a real payment and a real receipt, but with our own
provider, the lab's own CA and loopback addresses, so none of the gaps named above is
closed by it.

The ZT10 report records the machine it ran on (the other machine is reported as not
tested live) and two results: "invoice shown and paid from her wallet" (tested or
failed) and "receipt seen" (tested only if it appears). If the fixed no-receipt text
shows instead, the receipt part is recorded as not tested and ZT10 stays open.

### 3.12 Package tips: recipients and split (ZT11)

Recipients:

- `PackageLookup::tip_recipients(id)` (apps/desktop/src-tauri/src/signal.rs; the hub
  holds `packages: Arc<dyn PackageLookup>`, and tests substitute it). `CliPackages`
  reads the manifest of `bo2rust` or `skycraft` from the CLI's `catalog` output,
  through `Ports`, with the 2-minute bound of a status read. Any other id is refused
  (`ZAP_TARGET_REFUSED`). The lookup runs before the social service starts.
- The CLI's `catalog` output is not validated, and the desktop backend does not depend
  on `nosblox-core`, so the reader (`zap::tip_recipients`) checks it itself: the JSON
  `id` equals the requested id; an absent or empty `tipRecipients` is
  `ZAP_NO_RECIPIENTS`; otherwise an array of 1 to 8 objects with exactly `pubkey`,
  `weight`, `role`; `pubkey` is 64 lowercase hex and a point on the curve; `weight` is
  an integer from 1 to 10,000; `role` is one of `author`, `porter`, `upstream`,
  `component`; no duplicate `pubkey`. Anything else, a `null` list included, is
  `ZAP_RECIPIENTS_INVALID`, and so is any failure to read the manifest (a missing CLI
  included). No relay or provider is contacted. The flow checks the count, the
  weights, the keys and duplicates again.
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
- `zap_open` for a package is refused as a whole with `ZAP_RECIPIENT_UNAVAILABLE`
  when any recipient has no usable `lud16` or `lud06` or fails a 3.2, 3.3 or 3.4
  offline rule. `zap_resolve` is refused the same way when any recipient's pay request
  fails. The message starts "Recipient N", N being the zero-based index; the window
  reads only that number and shows its own fixed sentence.
- `modes[]` lists a zap mode only when every recipient has `canZap` true.
- `zap_review` refuses the whole tip with `ZAP_SPLIT_INVALID` when any share is below
  1 sat or outside that recipient's `minSat..maxSat`. No invoice is fetched before the
  whole split is valid.
- If a later recipient's invoice fails, or the session expires after the first invoice
  was shown, the sequence stops and the dialog lists what was shown (3.10). The
  15-minute session limit restarts at each shown invoice.

### 3.13 Error codes

A closed set of 27 codes. Every message the backend sends is a fixed sentence, and the
window shows its own fixed message per code; remote text is never shown, and a
provider's `reason` is never read. A code the window does not know gets one generic
message. Two existing codes can also reach the window: `IDENTITY_MISSING` (`zap_open` with no identity) and `IO` (the list of
shown invoices could not be loaded; a fixed sentence).

| Code | When |
|---|---|
| `ZAP_TARGET_REFUSED` | a contact that is not in the follow list or whose key is not a point on the curve; an unknown package id |
| `ZAP_RECIPIENTS_INVALID` | a package's `tipRecipients` fails the 3.12 checks, or its manifest cannot be read |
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
| `ZAP_NOT_REVIEWED` | `zap_prepare` before a successful `zap_review`, or out of index order; `zap_review` after the first `zap_prepare` |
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
| `ZAP_SESSION_EXPIRED` | no live session; 15 minutes passed; the identity changed; the relay list was saved; a fourth `zap_resolve` that would contact providers; an open that a later open overtook; an invoice to record once shutdown has begun; no service running; a malformed session or zap id |
| `ZAP_OPEN_FAILED` | the wallet sink refused the string or failed |
| `ZAP_HISTORY_FAILED` | the history file could not be read or saved when an invoice was to be recorded, so no invoice is shown (3.8) |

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

### 3.15 Regtest lab (ZT12 to ZT14)

Emma, 2026-11-16: "Can't we set up a proper test environment using Lightning Network
testnet accounts, wallets, and nodes?" and "permanently set up the test accounts and
necessary Lightning infrastructure so we can test real transactions in a controlled
environment". The lab is that environment. ADR 0013 records the choices.

Why regtest and not the public testnet:

- A public test network (testnet, signet) is other people's nodes, faucets and hosted
  providers. They come and go, and no hosted provider there is under our control.
- Regtest is a private Bitcoin network on this PC. The blocks, the nodes, the channel,
  the invoices and the payments are real protocol runs by the real programs (Bitcoin
  Core and LND). Only the coins are without value. Nothing leaves the PC.

What the lab is made of (`lab/lightning`, `crates/nosblox-social/examples`):

| Part | What it is | Where it runs |
|---|---|---|
| `bitcoind` | Bitcoin Core in regtest mode | Docker, no port published |
| `lnd-recipient` | the Lightning node that makes the invoices | Docker, no port published |
| `lnd-payer` | the Lightning node that pays; it stands in for the player's wallet | Docker, no port published |
| channel | one channel from payer to recipient, opened and funded by `up.ps1` | on the two nodes |
| lab provider | an LNURL-pay server with NIP-57 (`examples/lab_provider.rs`): pay request, callback, a real invoice from `lnd-recipient`, and a signed kind 9735 receipt once the node reports the invoice settled | a host process, `127.0.0.1:443` on Windows and `127.0.0.1:8443` elsewhere (`zap_lab::LAB_HTTPS_PORT`: macOS lets a program that is not root listen below 1024 only on the wildcard address), TLS 1.3, a certificate from the lab's own CA |
| lab relay | an in-memory relay inside the provider process | `ws://127.0.0.1:7447` |
| test accounts | two throwaway Nostr keys in the lab folder: `recipient` (profile with `lud16` `tips@pay.nosblox-lab.test`) and `provider` (signs receipts); the player's lab identity is made in the lab app | lab folder |
| lab folder | `%LOCALAPPDATA%\nosblox-lab` (macOS: `~/Library/Application Support/nosblox-lab`), or the folder `NOSBLOX_LAB_DIR` names: the CA certificate, the provider certificate and key, the keys, the lab app's data folder, logs. Never inside the repository | this PC |

The images are pinned by tag and digest in `docker-compose.yml`. The lab CA is made by
`setup.ps1` with the OpenSSL that ships with Git: its name constraint permits only
`pay.nosblox-lab.test`, and its private key is deleted once the provider certificate
is signed. The CA is never added to the Windows certificate store, and the hosts file
is not changed.

The lab build of nosblox. The shipped app cannot reach the lab, by design: it accepts
mainnet invoices only, public addresses only and the bundled web roots only (3.3, 3.6).
Testing against the lab therefore needs a separate build, made with the cargo feature
`zap-lab` (off by default; `nosblox-social` and, forwarding it, the desktop backend).
In that build `ZapClient::for_build()` returns the lab client in place of the
production one. It replaces; it never adds:

- Invoices: regtest (`bcrt`) only. A mainnet, testnet or signet invoice is refused.
- Names: the resolver knows `pay.nosblox-lab.test` alone and gives it `127.0.0.1`. It
  never asks DNS. Every other name fails as unreachable.
- Addresses: `127.0.0.1` alone. A public address is refused.
- Port: `zap_lab::LAB_HTTPS_PORT`, 443 on Windows and 8443 elsewhere (2026-11-28, for
  macOS). The URL, the Host header and the TLS name carry no port; only the port
  dialled on `127.0.0.1` differs. A normal build always dials 443.
- Trust: the only root is `ca.der` in the folder `NOSBLOX_ZAP_LAB_DIR` names. A missing
  or unreadable file leaves no root at all, so every handshake fails. There is no
  fallback to the bundled web roots.
- Unchanged: the URL and host rules (a URL port must still be absent or 443), TLS 1.3, the one TLS configuration
  function, no custom certificate verifier, the deadline and every cap, the pay
  request, zap request, invoice and receipt checks, the history and the dialog.

So a lab build cannot contact a real provider or show a real invoice, and a normal
build cannot reach the lab. The lab build also:

- requires `NOSBLOX_DATA_DIR` and `NOSBLOX_SOCIAL_RELAYS`, or fails with
  `LAB_ENV_REQUIRED`. The data folder must be named `app-data`, sit beside the lab's
  `ca.der`, and not be the default nosblox folder, so the lab build does not open the
  player's real identity. Each relay must be `ws://127.0.0.1:<port>`;
- opens relay sockets on this PC only, whatever relay list it is later given: the relay
  transport refuses every URL that is not `ws://127.0.0.1:<port>`, and every proxy, and
  the remote-signer code refuses a signer relay that is not one. A relay added in the
  lab window, a friend's relay list or a published relay list therefore cannot make it
  contact a public relay;
- takes the lab rule from the social crate's build, not from its own feature flag, so
  the lab client and the lab rule cannot be switched on separately;
- is a debug build only: with the feature on, a release build of the desktop app does
  not compile. (The CLI bridge honours the data-folder variable in debug builds only.)
- is started by `run-app.ps1` with an empty folder as the Steam library, so it sees no
  games: it is for tips only, and no real install can be made from it;
- is Windows only for now. On macOS a lab build would share the login-keychain item
  of the real app, so it must not be built there;
- reports its network through the command `zap_network` (`mainnet` or `regtest`); the
  window shows a fixed banner and a fixed line on the invoice step, and does not offer
  the wallet handoff, when it is `regtest`.

nosblox still never pays. In the lab the payment is made by `pay.ps1`, which tells
`lnd-payer` to pay the newest open invoice of `lnd-recipient` and refuses any invoice
that does not start with `lnbcrt`. It prints the amount and the hashes first, and
`pay.ps1 -Show` prints them and pays nothing. No payment code is in a nosblox crate's
`src`.

Known limits of the lab itself. The relay on port 7447 has no sign-in: any program on
this PC can read and write it. The provider makes an invoice for any local request (at
most 8 unsettled at a time), and `pay.ps1` with no argument pays the newest open one,
whoever asked for it; the coins have no value. The containers start again with Docker
until `down.ps1` is run. The channel holds 1,000,000 sats, so tips above about 980,000
sats fail.

The scripts (`lab/lightning`): `setup.ps1` (folder, certificates, keys), `up.ps1`
(start, fund, open the channel, start the provider; safe to run again), `status.ps1`,
`pay.ps1`, `down.ps1` (stop; keep everything), `reset.ps1` (remove), `run-app.ps1`
(start the lab build of the app), `check.ps1` (the whole exchange without the window:
the lab build's own client asks for an invoice, the payer node pays it, and the check
waits for a receipt that passes 3.7) and `common.ps1` (shared helpers). The volumes and
the lab folder persist, so the lab is set up once and started again with `up.ps1`.
`up.ps1` never downloads by itself: it names the missing images and stops, and only
`up.ps1 -Pull` fetches them. LND stops reporting a synced chain when the newest block
is over two hours old, so `up.ps1` and `pay.ps1` mine a block first.
On macOS `lab/lightning/lab.sh` does the same with subcommands (`setup`, `up`,
`status`, `pay`, `check`, `down`, `reset`); `lab.sh run-app` refuses there, because a
lab build of the app would share the real app's login-keychain item (2026-11-28).

What a lab run proves, and what it does not:

- Proves, with real nodes: the pay request and callback over TLS 1.3, a real invoice
  that passes 3.6, a real payment, and a real signed receipt that passes 3.7, through
  the real window over real IPC.
- Does not prove: a third-party provider (the lab provider is our own reading of
  LUD-06 and NIP-57), the bundled web roots, the public-address rule against a real
  host, mainnet, a phone wallet scanning the QR, or the `lightning:` handoff. Those
  stay with ZT10, the first real tip, which is Emma's (approval gate 5).

Approval gates. The two images are downloads (gate 1). A lab payment moves regtest
coins on this PC and contacts no one, so it is not a real payment and not a real
provider in the sense of gate 5; agents may run lab payments. Anything on a public
network, a hosted provider or mainnet stays Emma's.

## 4. Dependencies

ADR 0012 is the record: the exact dependency lines of
crates/nosblox-social/Cargo.toml, the nine crates Emma approved on 2026-11-15, the
`rustls` 0.23.46 security update and the lockfile changes. They are not repeated here.

- Capability reports add no dependency. The analyser reuses the `zip` and
  `sevenz-rust2` crates that core already has.
- Signature facts (2.1.1, ADR 0015) add no package. Core's Windows dependency line
  enables four more features of the already-locked `windows` 0.58.0:
  `Win32_Security_WinTrust`, `Win32_Security_Cryptography`,
  `Win32_Security_Cryptography_Catalog` and `Win32_Security_Cryptography_Sip` (the last
  two only because the `windows` crate puts `CRYPT_PROVIDER_DATA` and
  `WTHelperProvDataFromStateData` behind them). `cargo build --offline` resolved with
  `Cargo.lock` unchanged.
- The zap client uses `tokio` (`net`, `io-util`), `tokio-rustls`, `rustls`,
  `webpki-roots`, `httparse`, `bech32` and `sha2`, which were already locked, and two
  new crates with their dependencies: `lightning-invoice` for the invoice checks (3.6)
  and `qrcode` for the QR matrix (3.9). No invoice parser is written in nosblox.
- The desktop's npm dependencies did not change.

Rules the code keeps:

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
4. A change to either lock file (Cargo.lock and apps/desktop/src-tauri/Cargo.lock) is
   the coordinator's, is recorded in ADR 0012, and holds only the intended packages.
   Neither lock file holds an `aws-lc` package.

The Mac fetches the same crates when it next builds; that is the same approval.

## 5. Risk, review and files

- Work mode: zap tips are `high_risk` (they sign with the player's identity and send
  the player's IP address to third-party hosts). The capability report is `standard`,
  with two parts reviewed as `high_risk`: `fetch`, because it shares the download
  path, and the report and lineage hook in the `install` and `prepare` approval step.
  That hook is `install_approval`, around the unchanged `approve_native_hashes_output`
  (which `launch` also calls, with no reports), and `prepare_port`. Tests show that a
  corrupt, unwritable, full or locked `lineage.json` and an unwritable report store
  leave approval and install behaviour unchanged. TV6, when it starts, is `high_risk`
  (deploy approval gate).
- Review budget: one independent review of each area after implementation, one fix
  round, one recheck. Open findings after that are recorded in the backlog, not looped.
  As of 2026-11-15 the review and the fix round are done.
- Still to do, in order: a compile and test run on macOS; the read-only check of
  built BO2Rust outputs (VA16 b); Emma's live tip (ZT10).

Files. The layout is flat, so the whitelist `.gitignore` needed no new line. A file in
a new source folder is ignored by `.gitignore` line 2 (`*`) and would be missing from
a commit; new files go only where an allow rule exists, and never with `git add -f`.

| Area | Files |
|---|---|
| Analyser (TV1) | `crates/nosblox-core/src/inspect.rs` (report types, format detection, merge), `inspect_pe.rs` (PE parser and table), `inspect_jvm.rs` (constant-pool parser and table), `inspect_archive.rs` (ZIP, JAR and 7z walk). Tests: `crates/nosblox-core/tests/inspect.rs`, and unit tests beside the code in `inspect.rs`, `inspect_archive.rs` and `inspect_jvm.rs`. Fixtures: `tests/inspect_support.rs`, which uses only `std`, builds PE, class, ZIP, stored 7z, Mach-O and ELF bytes, and is included by path from the CLI tests too |
| Report store, lineage, diff, evidence (TV2, TV3) | `crates/nosblox-core/src/reports.rs`. Tests: `crates/nosblox-core/tests/reports.rs` |
| Signature facts (TV12, HX16) | `crates/nosblox-core/src/signature.rs` (facts, Authenticode, commit parser), the fact stores and `Options::signatures` in `reports.rs`, `runtime::read_commit_object`, `inspect` and `record_source_signature` in `crates/nosblox-cli/src/reports.rs`, the hook in `prepare_port` (`main.rs`). Tests: `crates/nosblox-core/tests/signature.rs`, unit tests in `signature.rs`, the `inspect` cases in cli `tests/reports_cli.rs`, `tests/reports_prepare.rs` (VA20) |
| Blocklist writer (TV5) | `crates/nosblox-core/src/trust.rs` |
| Guarded reader | `crates/nosblox-core/src/components.rs`: `read_archive_bytes`, `guard_coder` and `guard_seven_header` are `pub(crate)`. One change of behaviour, on the install path too: the 7z guard refuses a coder that declares 0 input or 0 output streams (`INVALID_ARCHIVE`), and the per-coder size check uses the crate's bounds-checked lookup. Test: `crates/nosblox-core/tests/components.rs` |
| CLI (TV4, TV5) | `crates/nosblox-cli/src/reports.rs`, `fetch.rs`, `blocklist.rs`, and the hooks in `main.rs` and `ports.rs`. Tests: `src/reports_tests.rs`, `tests/reports_cli.rs`, `tests/reports_prepare.rs` (Windows only) |
| Zap client | `crates/nosblox-social/src/zap_policy.rs` (URL, host and address rules), `zap_http.rs` (the HTTPS client), `zap_lnurl.rs` (addresses, tip profile, pay request), `zap_request.rs` (relays and the zap request), `zap_invoice.rs` (invoice checks, QR), `zap_receipt.rs` (receipt checks and watch state), `zap_history.rs` (the store), `zap_split.rs` (the split), `zap.rs` (the flow and its session). The `ZAP_*` codes are in `error.rs`. `service.rs` adds `zap_view`, `zap_profiles`, `start_with_zap_client` and `sign_zap_request`, the only signing entry for tips. Tests: `tests/zap_proto.rs`, `tests/zap_net.rs`, `tests/zap_flow.rs`, and `src/zap_tests.rs` (unit tests of the flow at shutdown) |
| Desktop backend (ZT7, ZT11, TV8) | `apps/desktop/src-tauri/src/zap.rs` (commands, recipient reader), `admit.rs` (wallet sink), `bridge.rs` (`fetch`, and the test-only guard of rule 1.9), `ports.rs` (`status_view`, `prepare_view`), `signal.rs` (`tip_recipients`), `social.rs` (hub methods), `main.rs` (registration). Tests: `zap_tests.rs` and the other `*_tests.rs` files |
| Desktop frontend (ZT8, TV8) | `apps/desktop/src/api/zap.ts`, `mockZap.ts`, `reports.ts`; `src/components/ZapDialog.tsx`, `ZapHistory.tsx`, `QrCode.tsx`, `CapabilityReports.tsx`, `zap.css`, `reports.css`. Tests: `tests/zap-api.test.ts`, `zap-dialog.test.ts`, `zap-entry.test.ts`, `capability-reports.test.ts` |

- Fixture vectors live in `.rs` files, or as JSON only in
  `crates/nosblox-social/tests/data/*.json` (core has no `tests/data` allow rule). The
  synthetic TLS certificates of ZA2b are DER constants in `tests/zap_net.rs`; no CA
  private key is in the repository.
- Before each push the coordinator runs `git check-ignore -v --no-index` on every new
  file (each must show a `!` allow rule) and `git status --short --ignored -- crates
  apps/desktop/src apps/desktop/src-tauri/src`; no source file may be listed as
  ignored.
- Rows that open a loopback socket (ZA2, ZA2b, ZA3, ZA6, ZA8, ZA9, ZA10 and the flow
  tests) cannot run inside the Codex sandbox, which blocks sockets.

## 6. Acceptance

Fixture checks. A TV or ZT row is done only when every check listed against it is
marked tested, with no clause left under "not tested" or "added with the review
corrections", and its live check, where one is named, has passed. Fixtures are
generated by the tests (rule 1.9). VA4, VA7, VA9, VA13, VA14 and VA18 carry their
negative cases inline and have no separate control.

How to read the Status column:

- **Tested** names the test files. It means those tests exist and passed on Windows on
  2026-11-15, in the coordinator's full run on the corrected code (root workspace
  1,128 tests, backend 144, window 1,073). No row has run on macOS (2.9).
- **Not tested** names a clause that no test covers, or that only a later run can
  cover.
- **Not built** names a clause the code does not do.
- **Added with the review corrections** marks a clause the review corrected after the
  first run, and names the test added or changed with it. The row states what the
  corrected code does. These tests are part of the full run above and passed in it.
  The test counts in a "Tested" entry are those of the run before the review; tests
  added later are counted apart.

Fixture reach. `select_game` admits only the measured `SkyrimSE.exe`, so on a synthetic
game folder `plan skycraft --json` has `digest: null` and the binary's `install` and
`fetch` cannot get past the digest check. No test seam is added to game admission. The
passthrough steps are therefore tested as functions that take a built `Plan`:
`install_approval` (store the reports, print the state sentences, run the unchanged
gate, append lineage) and the body of `fetch` after its digest check, on a fixture plan
with a pre-cached synthetic archive. Through the binary: `plan skycraft --json`,
`inspect`, `status --json`, `port-status --json`, the `blocklist` commands, the
refusals of `fetch`, and the real `prepare` on a runtime folder seeded with synthetic
outputs.

Paths in the table: "core" is `crates/nosblox-core/tests`, "cli" is
`crates/nosblox-cli`, "social" is `crates/nosblox-social/tests`, "backend" is
`apps/desktop/src-tauri/src`, "window" is `apps/desktop/tests`.

| ID | Rows | Check | Status |
|---|---|---|---|
| VA1 | TV1 | A synthetic PE with a known import table gives exactly the expected capabilities, counts and evidence; PE32 and PE32+; delay-load and ordinal imports; one positive case per accepted name of the 2.1 expansions. `api-ms-win-core-processthreads-l1-1-0.dll!CreateProcessW` gives `process-start`. An import DLL recorded as `WS2_32` (no extension) gives `network` with evidence `ws2_32!connect`. `ZwWriteVirtualMemory` gives `process-injection`; `LdrLoadDll` gives the note. Control: a PE importing only `_execute_onexit_table`, `_initialize_onexit_table`, `RegQueryValueExW` and `CreateProcessorGroupX` (a synthetic near-miss) reports no capability | Tested: core `inspect.rs` (13 `va1_*` tests) |
| VA2 | TV1 | Malformed and hostile PEs (truncated headers, out-of-range RVAs, a wrapping RVA, looping descriptors, 10,000 sections, names without a terminator) give `partial` or `none`, never a panic, an unbounded read or a count above the stated bounds. An over-long import name followed by a listed import: both counted, `full`. A 16,385th function: `partial`/`bounds`, earlier imports kept. A CLR-header PE: `partial`, `managed-code-not-analysed`, native imports still reported. A section whose raw data reaches past the address of a section at a higher address, and a raw pointer that is not a multiple of 512, each give `partial`/`malformed` with `pe` filled; raw data that ends exactly at the next section's address stays `full`. Control: each file without its defect gives `full` | Tested: core `inspect.rs` (17 `va2_*` tests; single-byte and random damage sweeps, no fuzzer). Added with the review corrections (5 more `va2_*` tests): the two section-layout cases (`va2_a_section_whose_raw_data_covers_a_later_sections_addresses_is_never_full`, `va2_a_raw_pointer_that_is_not_a_multiple_of_512_is_never_full`) and the exact boundaries of 96 sections, a 4,096-byte name scan and a 256-byte name cut (tests only; those bounds did not change) |
| VA3 | TV1 | A synthetic class file and a JAR give the expected JVM capabilities, one positive case per accepted name. A Long before a Methodref keeps the names correct. With no panic: a truncated pool, a Long as the last entry, an unknown tag, a Utf8 length past the end, an index outside the pool, an index to the wrong tag. A class referencing `java/lang/reflect/Method.invoke` gives `uses-reflection`; one without it does not. Control: a class referencing only `java/net/SocketAddress`, `java/net/SocketException` and `java/lang/ProcessBuilderX` (a synthetic near-miss) reports no capability | Tested: core `inspect.rs` (13 `va3_*` tests) |
| VA4 | TV1 | The same bytes give byte-identical report JSON; a one-byte change in an import changes the report; the default limits are the documented bounds | Tested: core `inspect.rs` (5 `va4_*` tests) |
| VA5 | TV2 | The caller reads the bytes once, hashes that buffer and analyses the same buffer. Fixture: record the hash, change one byte of the file, run `inspect`: nothing is written under `<data>/reports/` for it, no report is returned, and the file is listed in `unavailable` with `hash-mismatch`. A fixture port output and a fixture kept-in-place file that each have a second hard link still produce a stored report. A planted report for an unapproved hash is replaced by the computed one. Controls: a link at the path, and a linked folder in the path, give no bytes; a file over the cap (the library test passes a small cap to `read_pinned`) gives a report with `analysis: none` and `reason: too-large` in `reports`, is not in `unavailable`, and nothing is stored | Tested: core `reports.rs` (5 `va5_*` tests), cli `tests/reports_cli.rs` (1). In that run the symlink control could pass without checking anything on a PC that cannot create a symbolic link; on the PC of the run the link was created. Added with the review corrections: a linked folder in the path gives no bytes (`va5_control_a_linked_folder_in_the_path_gives_no_bytes`; a junction on Windows, a symbolic link on Unix; runs by default). The file-symlink control (`va5_control_a_link_at_the_path_gives_no_bytes`) is now `#[ignore]` on Windows, which needs the create-symbolic-link privilege, fails instead of passing when run without it, and always runs on Unix; it is reported to pass on this PC with `--include-ignored` |
| VA6 | TV2 | Lineage and diff. Entries are appended only by the install approval step and by `prepare`, never by `inspect`. Approving version 2 after version 1 shows exactly the added and removed capabilities. Version 2's archive has a different file name and its archive diff still fires. A capability that appears only in a nested member that is new in version 2 is in the archive diff's `added`. A written container has its own diff. A version that only adds a note shows the new-notes sentence. A `partial` new version against a `full` baseline keeps `added`, empties `removed` and gives `not-fully-analysed`. A side with `analysis: none` gives `not-analysed`. An `analyzer` change gives `analyzer-changed`. A hash approved before lineage existed gets its entry on the next passing run. A declined approval appends nothing. The baseline is the newest other hash in the same slot, never an older one. Control: a first approval gives `no-baseline`, not a list of added capabilities | Tested: core `reports.rs` (2 `va6_*` tests, every diff reason), cli `src/reports_tests.rs` (1, the install step as a function), cli `tests/reports_prepare.rs` (1, the real `prepare`; Windows only). Not built: a container decided by its content. A written file named `x.dat` that is a ZIP gets no report, and one named `x.zip` that holds no archive gets one (2.2 decides by name) |
| VA7 | TV4 | `plan skycraft --json`, `port-status --json`, `prepare --json`, `status --json` and `inspect --json` carry the new members with the documented shape (keys and types; `prepare` report content differs by platform). Existing members are unchanged. `plan bo2rust --json` is byte-identical to before. `plan --json`, `status --json` and `port-status --json` leave the data folder byte-identical (a listing with sizes and hashes before and after); `inspect` writes only the report store | Tested: cli `tests/reports_cli.rs` (4 `va7_*` tests), `tests/port_cli.rs` (the old `port-status` shape still compares whole), `tests/reports_prepare.rs` (Windows only) |
| VA8 | TV3 | Evidence never reports `scanned`, `source-matched` or `reviewed`; every check at its best value still gives `unverified`; no manifest field can set a level. A revoked hash gives `blocked` through `status --json` (deployed fixture, hash added to `blocklist.json`) and `port-status --json` (built fixture, output hash revoked). A Mach-O output gives the package outcome `not-analysed`; a port built only from PE files gives `ran`. An invalid blocklist file gives `unreadable`, never `not-listed`. `status` never reports `hash-pin: matches`. A `plan --json` that succeeds reports `listed` and `level: blocked` when a hash that only `install` checks is on the blocklist (a `require-file` pin, the game executable), with the rest of its output and the data folder unchanged. Controls: `plan --json` with a revoked hash of the plan's own files exits non-zero with `REVOKED_HASH` and prints no `evidence`; a drifted game and a changed kept file give `level: unverified` | Tested: core `reports.rs` (2 `va8_*` tests), cli `tests/reports_cli.rs` (3). Added with the review corrections: `listed` from a `plan --json` that succeeds (`va8_plan_json_reports_blocked_for_a_hash_that_only_install_refuses` in cli `tests/reports_cli.rs`). That test does not run `install` on the listed plan |
| VA9 | TV5 | `blocklist add`, `remove`, `list`: bounds, confirmation; a blocked hash stops install and launch and leaves uninstall usable. A duplicate add, a reason with a control character, an add that would pass 1 MiB, and an add while the operation lock is held each leave the file byte-identical and loadable by the normal reader. After every successful add and remove the file loads and has link count 1 | Tested: core `reports.rs` (2 `va9_*` tests), cli `tests/reports_cli.rs` (2), cli `src/reports_tests.rs` (1, the install approval step) |
| VA10 | TV8 | Desktop: the report and diff render for both package kinds on the real backend path (a `status_view` test for BO2Rust), not the mock alone. The members survive `status_view`; absent members keep the defaults; a report over the bound, a 17th report, a report whose key matches no output and a report that names another hash are each dropped. A `prepare` result that carries reports, diffs and evidence reaches the window without them. Untrusted strings are bounded (a DLL name with bidi and control characters). A synthetic Mach-O header, an import-free PE and a truncated PE each show their fixed sentence. No evidence row has a tick or the `ok` colour. Consent is disabled until a `full` report, or the fixed `partial`, `none` or no-report sentence, is shown. Control: with none of them consent stays disabled | Tested: backend `ports_tests.rs` (2 `va10_*` tests and the two projection tests), window `capability-reports.test.ts`. Changed with the review corrections: the real-CLI test `va10_real_cli_port_status_reaches_the_window_with_reasons_and_evidence` now gives the CLI an empty Steam root beside its temporary data folder, and checks that no game was found and both folders stay empty. In the run before the review it set no Steam root; the review found that this leaves the CLI's game detection to this PC's Steam library (a read, no write; the scan itself was not observed). Not tested: the dialogs in a running window |
| VA11 | TV1 | Format: a thin Mach-O in both byte orders, a fat Mach-O with 2 architectures and an ELF give their format with `analysis: "none"`, `reason: "format-not-analysed"`. `CAFEBABE` followed by 44 is `macho`, by 45 is `class`. Empty input gives `empty`; random bytes give `unknown`. A PE with a JAR appended and offsets rewritten reports PE imports and JVM capabilities with `format: pe` and `archive-appended`. A PE followed by a bare empty ZIP end record still reports its imports. A PE with a JAR appended and offsets not rewritten gives `partial` and `archive-unreadable`. A 7z with a ZIP appended has the members of both analysed. A JAR with a byte after its end record is reported as an archive that could not be read, never `full`: alone (`unknown`, `none`/`malformed`, `members` with zero counts), nested (counted in `skipped`) and appended to a PE (imports kept, `partial`/`malformed`). Controls: an end record that does not start in the final 65,557 bytes, and a bare signature with no directory record behind it, are no archive; an ELF named `x.dll` is still `elf` | Tested: core `inspect.rs` (10 `va11_*` tests). Added with the review corrections: the JAR with bytes after its end record (`va11_an_archive_with_bytes_after_its_end_record_is_unreadable_not_unknown`) |
| VA12 | TV1 | Containers: a 7z and a ZIP holding the same files give the same capabilities and member counts. Layers: in zip(1) > zip(2) > zip(3) > jar(4) the class inside the layer-4 JAR is analysed; with one more level the inner archive is not opened, counts in `skipped` and gives `nested-too-deep` and `partial`. Names: a class named `Aux.class`, `a.class` beside `A.class`, a member name holding ESC bytes, a member with a traversal path and an entry named `x/` that has data each carry a capability that is reported. Two members with the same name give `partial` and `duplicate-member-names`. One encrypted and one unsupported-method ZIP member count in `skipped` (`members-skipped`, `partial`) and the rest are analysed. With lowered `Limits`, a member or nested archive whose size exceeds the remaining budget is not decoded; `skipped` and `truncated` are set. Each `partial` case of this row has `reason: bounds`. A 7z coder that declares 0 input or 0 output streams means the archive is not opened, with no panic. A ZIP member is charged the larger of its declared and its compressed size. A record with a ZIP64 block of 24 bytes or more beside a real 32-bit field, or with two ZIP64 blocks, closes the archive, also when the values are equal. A ZIP with many earlier end records is refused after its first directory. Control: an archive with none of these defects has `skipped: 0`, no note and `full` | Tested: core `inspect.rs` (27 `va12_*` tests; the slow single-byte sweep of a compressed 7z is `#[ignore]` and passed once by hand). Added with the review corrections (5 more `va12_*` tests): the 0-stream coder (`va12_a_7z_coder_without_an_output_or_input_stream_is_not_opened`, and `seven_zip_coder_without_an_output_or_input_stream_is_refused` in core `components.rs` for the guarded reader), damage to a 7z header with two coders (`va12_damage_to_a_7z_header_with_two_coders_never_panics`), the compressed-size charge (`va12_members_are_charged_their_compressed_size_when_it_is_larger`), the ZIP64-block refusal (`va12_a_zip64_block_beside_real_32_bit_fields_closes_the_archive`) and the directory byte allowance (`va12_a_zip_with_many_earlier_end_records_is_refused_after_the_first`, which checks the outcome only; the unit test `a_refused_directory_is_not_retried_from_every_earlier_end_record` in `inspect_archive.rs` measures the bytes read). Not tested at all: 7z blocks that decode through more than one coder; ZIP members written with a data descriptor |
| VA13 | TV1 | Each of the 15 notes has one fixture that sets it and one that does not; each `packer-section` name has a test; entropy fixtures stay far from the threshold (a repeated 0..=255 ramp is 8.0, one repeated byte is 0). Nine matching imports give `count: 9` and 8 sorted evidence entries. No entry exceeds 300 bytes with a 256-byte name inside a nested member path, and none is cut inside a `\xNN` escape | Tested: core `inspect.rs` (6 `va13_*` tests) |
| VA14 | TV2 | Store and lineage: a hand-built report over 1 MiB is not stored. A stored report with another `analyzer`, an unknown schema or a `sha256` that differs from its file name is not used. A corrupt file is treated as missing and replaced by the next write. A stored report stands in only for a hash with a lineage entry. The plan digest, an existing ledger and an existing approval record do not change when reports are stored. The 9th approval under a key drops the oldest. At 4,096 keys or 1 MiB the approval is still recorded and the lineage append is skipped with a warning on stderr. A corrupt or unwritable `lineage.json`, and a held `lineage.lock`, leave approval, install behaviour and the exit code unchanged. `launch` stores no report and prints no state sentence. A lineage key the reader would refuse is left out with one warning and the record still loads. A stored file of exactly 1 MiB is read and one byte more is not | Tested: core `reports.rs` (4 `va14_*` tests), cli `src/reports_tests.rs` (1), cli `tests/reports_cli.rs` (1), cli `tests/reports_prepare.rs` (1, Windows only). Added with the review corrections (4 more in core `reports.rs`, 1 more in cli `src/reports_tests.rs`): a junction or link at `<data>/reports` is never read or written through (`va14_control_a_linked_reports_folder_is_never_read_or_written_through`, runs by default); a report, lineage or lock file that is a link is refused (`va14_control_a_linked_report_lineage_or_lock_file_is_refused`; `#[ignore]` on Windows, always runs on Unix, reported to pass on this PC with `--include-ignored`); the 1 MiB boundary (`va14_a_stored_file_of_exactly_one_mebibyte_is_read_and_one_byte_more_is_not`); the refused lineage key (core `va14_a_key_the_reader_would_refuse_is_left_out_and_the_record_still_loads`, cli `va14_a_name_the_lineage_reader_would_refuse_is_one_warning`) |
| VA15 | TV4 | Human output: the state sentence appears before each `NATIVE APPROVAL:` line of `install` and `prepare`, for one file with capabilities, one `full` with none, one `partial` and one `none`. Every state and diff row has its fixed text. A `full` report with no capability and a note prints its notes line. Human `plan` prints only closed-set text and `inspect` adds the escaped evidence. Control: no output holds a bare `can:` line | Tested: cli `src/reports_tests.rs` (3 `va15_*` tests), cli `tests/reports_prepare.rs` (Windows only) |
| VA16 | TV1-TV5 | Real artifacts, read-only: no download, no game-folder write, no launch. (a) An `#[ignore]` test takes the path of the cached SkyCraft archive from `NOSBLOX_TEST_SKYCRAFT_ARCHIVE`, checks SHA-256 `1133ecde384d70d5261cbc9ba149bc7b544e1653b78846a1623b56241bb392c3` first, fails (not skips) when the file is absent and never reads the real data directory implicitly. Its expected values: `analysis: full`, `truncated: false`, `members.total` 3,630, `pe` 37, `class` 2,556, `archives` 52, `skipped` 0, and no `nested-too-deep`, `archive-appended`, `archive-unreadable` or `managed-code-not-analysed` note. The review corrections (the PE section-layout rule, bytes after an end record, the ZIP64-block refusal, the compressed-size charge) did not change them. (b) The coordinator copies the BO2Rust runtime record and its recorded outputs into a temporary data folder, runs `inspect bo2rust --data-dir <temp>` there, records format, `analysis`, member counts and capabilities, and deletes the folder. The default data folder is only read | (a) Tested: core `reports.rs`, run once by the coordinator on Emma's PC on 2026-11-15 against the cached archive, on the corrected code: passed with exactly these values; the report lists `native-library`, `network`, `process-injection`, `process-start` and `registry-write`. (b) Not tested: this PC holds BO2Rust builds of older pins only, none of the pinned revision |
| VA17 | TV1-TV5, TV8, rule 1.5 | Fixed strings: the strings added by TV rows (capability texts, note texts, check names, outcomes, state sentences, diff texts, blocklist texts) live in one table per surface. A test checks, by whole word and ignoring case, that none contains `safe`, `clean`, `clear`, `verified`, `trusted`, `malware` or `virus`, or the phrase "no capabilities". Excluded: the level name `unverified`, the fixed "not a safety result" and "not a safety verdict" sentences, file-derived evidence strings and `blocklist --reason` text. Each fixed text has a test. Control: adding "clean" to a table fails the test | Tested: a unit test in `crates/nosblox-core/src/inspect.rs` (capability and note texts), cli `src/reports_tests.rs` (the CLI's report and blocklist constants), window `capability-reports.test.ts` (the desktop table). Not tested: CLI text outside those constants. One older refusal text, "import a verified local copy", holds a listed word; it predates this work and was not changed |
| VA18 | TV4, TV8 | `fetch`. Through the CLI on a fixture: a wrong digest gives `PLAN_CHANGED`; a revoked hash gives `REVOKED_HASH`; each run leaves the data folder and the game tree byte-identical. Through the function `fetch` calls after its digest check: an uncached `direct` artifact without approval returns `DOWNLOAD_APPROVAL_REQUIRED` and creates no file and no folder; with every `direct` artifact pre-cached it returns the `cached` list with no network; a `manual` artifact is not requested; the game tree, `<data>/ledgers`, `<data>/approvals` and `<data>/reports` are unchanged. A source check finds no call to the approval step, the confirmation or the install in the `fetch` code. The desktop `fetch` bridge command builds exactly the 2.7 arguments and refuses without the download consent | Tested: cli `src/reports_tests.rs` (2 `va18_*` tests), cli `tests/reports_cli.rs` (1), backend `bridge_tests.rs` (the argument test on every platform; the real-CLI wrong-digest test on Windows only), window `capability-reports.test.ts`. Not tested: a download that succeeds. It first happens as an approved real download (gate 1) |
| VA19 | TV12 | Authenticode facts (2.1.1). The flags read back from the built `WINTRUST_DATA` are exactly no UI, no revocation, one file (no catalog), verify then close, cache-only URL retrieval plus revocation-check-none. An unsigned synthetic PE gives `no-embedded-signature`; a non-PE (text, ELF, ZIP) gives `not-pe`; a PE from an archive member gives `inside-archive` (control: the same bytes on disk do not); over the cap gives `too-large` before any read (control: at the cap it is asked); bytes without the recorded hash, a missing file and a path leaving its root give `error`; the other-platform fact. Every answer maps to the closed set; a refused signature keeps its code and drops the names. Hostile signer names (terminal escapes, backslash paths, bidi controls, NUL and line breaks, 10,000 bytes) are escaped, at most 256 bytes and printable. A real system file with an embedded signature, copied to a temporary folder under a name with no extension, gives `signed-valid` with a signer; the copy with one DOS-stub byte changed gives `signed-invalid` `0x80096010`. Only `Options::signatures` computes facts, the reports are identical with and without it, and the store keeps a fact beside its report and refuses planted facts (an unknown member, `verified`, a checked revocation, an unescaped or over-long name, another hash, another schema, a refused signature with a signer). `inspect --json` and human `inspect` carry the facts, and the stored files are exactly the reports and their facts | Tested on Windows, 2026-11-19, by the lane run: core `tests/signature.rs` (12 `va19_*` tests; the system-file test used `System32\ntoskrnl.exe`), 2 unit tests in `src/signature.rs`, cli `tests/reports_cli.rs` (the two `inspect` tests, extended), cli `src/reports_tests.rs` VA17 (now with the fact texts). Not tested: macOS; a signature chain that needs a certificate not cached on this PC; that the flags stop all network traffic (no capture was made); the desktop |
| VA20 | HX16 | Source facts (2.1.1). A `gpgsig` or `gpgsig-sha256` header in OpenPGP, SSH, X.509 or another armour gives `present-not-checked` with its format, `key: none-pinned` and `tag: not-named`; no header, a header only in the message or in a continuation line gives `none`; no object, another object type, a bad rev or an object over 1 MiB gives `not-read`. No value says checked or verified, and a stored file that claims it, another key state, a missing format or an unknown member is refused. The commit object is read byte for byte from a local repository through `read_commit_object`; a commit not in the checkout is an error. Through the real `prepare` on the fixture repository: the fact is recorded on a declined and an approved run with no warning and an unchanged `prepare` output; a hand-written signed commit gives `present-not-checked`/`ssh`; `inspect` shows it in JSON and as the `SOURCE` block; a planted `verified` fact gives one warning and `source_signature: null` | Tested on Windows, 2026-11-19, by the lane run: core `tests/signature.rs` (4 `va20_*` tests), cli `tests/reports_prepare.rs` (1, Windows only). Not tested: a commit signed by a real gpg or ssh key; a partial clone; macOS; the desktop. Not built: tag signatures (the manifest names no tag) and any check against a key |
| VA21 | TV7 | Mach-O parser (2.1.2). A known thin file gives the exact report and JSON in all four header forms; other file types and a static-library slice give `format-not-analysed`; libraries from all five commands; symbol-table-only, chained-fixup-only and bind-stream-only imports are each read; ordinals name a library only in a two-level image; a fat file reports every slice; a Mach-O member is analysed and counts in `members.macho`, an ELF member in `members.elf`. Control: a file linking only libSystem with near-miss names (`_connection`, `_connect_`, `_OBJC_METACLASS_$_NSTask`, `connect` without its underscore, `libcurl-gnutls`) reports no capability | Tested on the Mac, 2026-11-28 (Codex lane tv7): core `tests/inspect_macho.rs` and `tests/inspect.rs`; coordinator re-run on Windows: root 1365 passed |
| VA22 | TV7 | Mach-O bounds. The 513th library command is `bounds` even when every name is unreadable; the 16,385th import is `bounds` per source; 44 overlapping slices stay within the table, command and entropy budgets (counter in a unit test); fat count 0 is `malformed`, 45 or more never panics; `CAFEBABF` is `macho`/`none`; random damage and single-byte sweeps never panic or pass a bound. Control: each file just under its bound is `full` | Tested on the Mac, 2026-11-28 (lane tv7), incl. unit-test counters over 44 slices; 24 of 24 mutation checks of the lane caught |
| VA23 | TV7 | Tables and texts. Every accepted name gives its capability or note from every source; `keychain-read` has its fixed text in core, the CLI and the window table and passes VA17. Control: a PE importing `CredReadW` still gives `credential-store`, and a Mach-O importing `SecItemCopyMatching` never does | Tested on the Mac (core and CLI tables); the window table test ran on Windows, 2026-11-28 (1351 vitest) |
| VA24 | TV7 | Analyser 2. A stored `analyzer: 1` report is not used by `status --json` (`not-available`) and gives `analyzer-changed` as a baseline; `inspect` replaces it. Control: a stored analyzer-2 report with a lineage entry is used | Tested on the Mac, 2026-11-28 (cli `tests/reports_cli.rs`) |
| VA25 | TV7 | Mac acceptance over SSH: the required cargo checks; `va4_the_running_test_program_is_read_as_its_platform_format` passes in its macOS branch (`macho`, `full`); VA16(b) on a temporary copy of the pinned BO2Rust runtime record and outputs: every output `format: macho`, `analysis: full`, `unavailable` empty; `network` for `t6-session` and `t6-client`, none for `t6-prepare` (it imports no network call; `nm -u` agrees); control: one flipped byte gives `hash-mismatch` and no stored report; the temporary folder is removed and the default data folder listing is byte-identical | Tested on the Mac, 2026-11-28 by the lane over the real pinned 5211c776 outputs (temporary copy; real folder unchanged): t6-session network and process-start, t6-client network, t6-prepare none; arm64 thin executables; the flipped-byte control gave `hash-mismatch` |
| VA45 | HX16 | Source tags (2.1.1). A fixture Git repository is generated at test time. It covers: signed annotated tags with hand-written OpenPGP, SSH, X.509 and other armour; unsigned annotated, lightweight and nested tags; a tag at another commit (`TAG_REV_MISMATCH`); a missing tag (`not-read`). Closed tag names and the 255-byte boundary are tested under v1 and v2. Refused: planted verified or checked values, unknown members, an inconsistent tag name or format, another rev, another manifest tag. Real `prepare` records the fact and refuses a mismatch, with and without cached runtime outputs. Inspect JSON and human output show the tag facts. The shared Git isolation includes `GIT_NO_LAZY_FETCH=1`. Every new test is mutation-checked | Fixture-tested on the Mac, 2026-11-28 (16d5ab5): 7 core and 3 CLI integration tests and 1 core unit test; 11/11 production mutations caught and restored; whole workspace 1304 passed. Windows: 1414 passed, 13 ignored, fmt and clippy clean (cc7f3ce). No real signing key and no signature check; partial-clone behaviour not tested |
| ZA1 | ZT1 | Address policy table: every refused range and name form is refused, each alone and mixed with a public address, with no connection made; the neighbours of each range are accepted. URL and host forms: other ports, userinfo, a fragment, an upper-case scheme, IP literals in every spelling, over-long labels and names. Control: public answers are dialled | Tested: social `zap_proto.rs` (8 `za1_*` tests and the percent-encoding test), `zap_net.rs` (1) |
| ZA2 | ZT1 | HTTPS client: every 3xx, a non-200 status, headers over 8 KiB, a body over 64 KiB, more than 80 KiB from the socket, a chunked body, a content encoding, missing or doubled framing headers, and seven kinds of stall are each refused or bounded: a lookup that never answers and five kinds of slow or missing reply end at the 5-second deadline, and connect attempts that never complete end at the 4-second connect budget. The name is resolved once per request. When the first address family does not answer, an address of the other family is tried next, and the reply still arrives inside the deadline; the dial order alternates the families, at most four attempts. Each case has a passing control | Tested: social `zap_net.rs` (11 `za2_*` tests). Added with the review corrections: the address-family case (`za2_a_stalled_address_family_does_not_hide_the_other_one`), and the "no connection" case of `za2_slow_and_stalled_replies_end_at_the_one_deadline` now expects three dials and an end at about 4 seconds, where it was about 5. Its upper time bounds could fail on a heavily loaded PC |
| ZA2b | ZT1 | The production dialer, called with a loopback address and the server name `pay.example.test`. (a) A plain-TCP server fails with a TLS error at once, not a timeout. (b) A TLS server with a certificate from a synthetic CA fails with an unknown-issuer certificate error. (c) Control: the same config function, given only the test CA as root, completes the handshake at TLS 1.3 for `pay.example.test` and refuses another name. (d) A source scan finds no `dangerous(` and one caller of the config function. The CA, leaf and leaf key are DER constants in the test file | Tested: social `zap_net.rs` (4 `za2b_*` tests). Not tested: a handshake against the bundled web roots; a TLS 1.2 refusal |
| ZA3 | ZT2 | Pay request: every malformed field is refused with its code; `lud16` charset and length; `lud06` decode, case and canonical form; a callback on a refused host is refused; the sat range and its empty case; the tip profile selection | Tested: social `zap_proto.rs` (11 `za3_*` tests, 2 `tip_profile_*` tests). Changed with the review corrections: `za3_lnurl_known_answer_from_nip57` no longer holds the address the NIP-57 example decodes to. It decodes the opaque string with the `bech32` crate, encodes it again to the same string and checks its form, so it no longer pins the decoded URL; the other `lud06` cases use a synthetic address on `lnurl.example.test`. `the_nip57_example_address_is_spelled_in_no_file_of_this_crate` scans the crate (rule 1.9) |
| ZA4 | ZT3 | Zap request: tags exactly as 3.5, in order; private, write-only, default and discovery relays are never named by a public zap; an anonymous zap names the default relays and never signs in; the bytes hashed are the bytes sent; the remote signer is asked for one kind 9734 event; a refused signature sends nothing to the provider; the anonymous key differs every time and is never the owner's | Tested: social `zap_proto.rs` (11 `za4_*` tests), `zap_flow.rs` (4), `zap_net.rs` (the over-the-wire test) |
| ZA5 | ZT4 | Invoice: wrong amount, missing amount, wrong description hash, `d` instead of `h`, expired, a timestamp too far ahead, wrong network, bad signature, bad checksum, Bech32m, mixed case and oversize are each refused; a valid one passes; an invoice that fails a check is never returned | Tested: social `zap_proto.rs` (9 `za5_*` tests and one more) |
| ZA6 | ZT5 | Receipt: wrong provider key, wrong invoice, altered description, wrong amount and a bad signature are ignored; the valid one is accepted once. The filter is exactly kinds, authors, `#p` and `since`, with no limit. A relay that sends 50 events off the filter leaves the watch and the other relay still counts | Tested: social `zap_proto.rs` (7 `za6_*` tests), `zap_flow.rs` (1 and the public-zap test). Not tested: a bad-signature receipt through a relay, because the relay library drops it before the watch sees it; the check itself is tested without a relay |
| ZA7 | ZT3, ZT7 | Private-only mode, a read-only identity, a provider without zap support and a mode without relays offer exactly the modes of 3.1, each refusal with its code | Tested: social `zap_flow.rs` (3 `za7_*` tests) |
| ZA8 | ZT7 | Desktop backend: no key, secret, URL or callback path in any IPC body or error; commands refuse without a session; refusals are tested at the real wallet sink, and the passing handoff goes through an injected opener that receives exactly `lightning:<invoice>` | Tested: backend `zap_tests.rs` (2 `za8_*` tests, a private tip only), `admit_tests.rs` (2), `social_tests.rs` (the no-identity test, Windows only). Not tested: public and anonymous zaps through the backend; the real sink with an admitted invoice (no test may open a wallet) |
| ZA9 | ZT7, ZT8, rules 1.6 and 1.7 | Product rules still hold: a tip changes no friends, invites, order or trust; no provider is contacted before Continue (after open the connection, lookup and dial counts are zero; control: resolve makes exactly one) | Tested: social `zap_flow.rs` (`za9_*` and the open test), window `zap-api.test.ts`. Not tested: "install and launch need no wallet" has no test of its own; core and the CLI do not depend on `nosblox-social` |
| ZA10 | ZT1, ZT7 | Test seam. (a) Source scans: the names that hand a client its test parts (`with_test_parts`, `start_with_zap_client`, `from_loaded_with_zap_client`) appear only at their definitions and in test code, in `nosblox-social` and in the desktop backend. (b) A hub built from `config_from` with debug on and `NOSBLOX_DATA_DIR`, `NOSBLOX_SOCIAL_ALLOW_LOOPBACK=1` and `NOSBLOX_SOCIAL_RELAYS` set refuses `name@localhost` and a `lud06` for `127.0.0.1`, and a loopback listener counts zero connections. (c) `ZapClient::production()` refuses regtest, testnet and signet invoices that a test client accepts | Tested: (a) social `zap_net.rs`, `zap_flow.rs` and backend `zap_tests.rs`; (b) backend `zap_tests.rs`; (c) social `zap_proto.rs` |
| ZT10 | ZT10 | Live, Emma: one small real tip to a friend by QR, and the receipt appears (3.11) | Not tested. Emma only (gate 5) |
| ZL1 | ZT12 | Lab client (3.15). A normal build: `for_build` is the production client and refuses a regtest invoice. A lab build: regtest invoices only (mainnet, testnet and signet refused); the resolver knows one name and gives `127.0.0.1`; the address rule accepts that address alone; another host fails at once with no socket; the roots are the one CA file or empty (missing, not a certificate, too large); a relay is `ws://127.0.0.1:<port>` or refused | Tested: social `zap_proto.rs` (`zl1_a_normal_build_uses_the_production_client`; in a lab build `zl1_a_lab_build_accepts_regtest_invoices_only`), social `zap_net.rs` (4 `zl1_*` tests in `mod lab`), `src/transport.rs` (`zl1_a_lab_relay_is_plain_ws_to_this_pc`). The lab tests run only with `--features zap-lab`. `tests/signal_presence_delivery.rs` is for normal builds only: it needs a `ws://localhost` relay |
| ZL2 | ZT12 | Source scans, every build: the lab module, the lab constructor, the lab address rule and the lab relay rule are compiled only behind the feature gate; the feature is declared, is not a default feature and nothing in the manifest turns it on; the lab variable is named in `zap_lab.rs` alone; no test network is named as a value outside the two gated lines; the client, policy, invoice and LNURL files read no environment variable and no file | Tested: social `zap_net.rs` (`zl2_the_lab_client_exists_only_behind_its_feature`, and the added needles of `za10a_*`), social `zap_flow.rs` (`za10a_*`, now naming `for_build`) |
| ZL3 | ZT12 | Desktop lab build. The lab rule: data folder and relays required, the folder named `app-data` beside `ca.der` and not the default folder, relays `ws://127.0.0.1:<port>` only, else `LAB_ENV_REQUIRED`; with the rule off nothing changes. The rule follows the social crate's build. `zap_network` returns the build's network. The desktop manifest keeps the feature off and forwarding only; the release guard line is present. Window: the banner shows only for `regtest`; the invoice step shows the test-invoice line in place of the wallet lines and offers no wallet handoff; an unknown network name is refused; a failed network call opens no invoice; mainnet markup is unchanged | Tested: backend `social_tests.rs` and `zap_tests.rs` in both builds, window `zap-api.test.ts` and `zap-dialog.test.ts`. Not tested: a running window; a release build with the feature (the guard was not tried) |
| ZL4 | ZT13 | Lab provider and scripts. The provider's pure parts (request parsing, zap request checks, description hash, pay request, receipt tags) and the whole exchange against nosblox's own client code with a stand-in node. The certificates: name constraint, path length, key usage, no CA key left. HTTPS on `127.0.0.1:443` without admin rights (on macOS `127.0.0.1:8443`, since a program that is not root cannot listen there below 1024): TLS 1.3 answers, TLS 1.2 fails, another CA or name fails. The scripts parse in PowerShell 5.1 and 7; `run-app.ps1` restores the environment and refuses without the lab folder; `reset.ps1` refuses when a deployment was made from the lab app | Tested: `examples/lab_provider.rs` (22 unit tests), and by hand on 2026-11-16 (the lab agent's runs against a scratch lab folder). Not tested: `reset.ps1 -Yes` and `pay.ps1 -Show` against the real stack; a lab folder path with a space. On macOS, `lab.sh` (3.15): run for real on 2026-11-28 (ZL5); its refusals probed by hand (a mainnet invoice, a non-invoice, a reset of a folder with an unknown or look-alike entry, bad `--sats`/`--wait` values); not tested there: `reset --yes` |
| ZL5 | ZT14 | The lab, for real. `up.ps1` from nothing: containers, 101 blocks, funding, a 1,000,000 sat channel, provider. `check.ps1 -Sats 21`: the lab build's client gets the pay request over TLS 1.3, gets a real invoice from `lnd-recipient` that passes 3.6, `lnd-payer` pays it, and a receipt arrives on the lab relay that passes 3.7 | Tested: run once by the coordinator on Emma's PC, 2026-11-16, with Bitcoin Core 32.1 and LND 0.21.8-beta: "PAID, 21000 msat, fee 0 msat", "receipt ok", exit 0. Not tested: the same tip through the app window over real IPC (it needs a person at the window); a second start after a reboot |

Tests outside the ZA rows, all tested on Windows: the history store (`zt6_*` in social
`zap_proto.rs`; the four end states in `zap_flow.rs`), the split (`zt11_*` in
`zap_proto.rs` and `zap_flow.rs`), the recipient reader and package tips through the
backend (`zt11_*` in backend `zap_tests.rs`), the session order and limits and the
lock tests (`zap_flow.rs`), the closed code set and its wording (`zap_proto.rs`), and
the tip dialog, the history list and the Tip entries (window `zap-api.test.ts`,
`zap-dialog.test.ts`, `zap-entry.test.ts`).

Added with the review corrections, besides the clauses marked in the rows above. They
passed in the coordinator's full run on the corrected code.

- The older of two overlapping `zap_open` calls loses (3.9):
  `of_two_overlapping_opens_the_later_one_stays_live` in social `zap_flow.rs`.
- A history write failure is `ZAP_HISTORY_FAILED` with a fixed sentence, and a history
  file that cannot be read is an error, never an empty history (3.8): three more
  `zt6_*` tests in social `zap_proto.rs` (one of them, the locked file, is Windows
  only) and `an_invoice_that_cannot_be_recorded_is_refused_with_a_fixed_sentence` in
  `zap_flow.rs`.
- Nothing is recorded or written to the history after shutdown, and shutdown waits
  for a write in progress (3.8): three unit tests in social `src/zap_tests.rs`.
- The closed code set has 27 codes: `zap_error_codes_are_the_closed_set_of_the_spec`
  in social `zap_proto.rs` was 26.
- The tip dialog (3.10), three more tests in window `zap-dialog.test.ts`: it stops
  saying that no provider was contacted once Continue is pressed; it has no Back once
  an invoice was asked for; it clears the comment when the chosen mode takes none.
  The split test there now checks the exact receipt state of each part.
- A backend test cannot start the repository's CLI build without a fixture Steam root
  and a data folder (rule 1.9):
  `real_cli_bridge_without_a_fixture_steam_root_and_data_folder_starts_nothing` in
  backend `bridge_tests.rs`. The real-CLI catalog test of backend `zap_tests.rs` now
  sets an empty Steam root too.
- The pool list of a class file grows as entries are read, with no change to any
  report: a unit test in `crates/nosblox-core/src/inspect_jvm.rs`.

Not tested after the corrections:

- The desktop backend with `ZAP_HISTORY_FAILED` and with the `ZAP_SESSION_EXPIRED` of
  an overtaken `zap_open`; both are tested in `nosblox-social` only.
- A plan that `plan --json` reports as `blocked` going on to `install`: no test runs
  `install` on such a plan. The window turns consent off for it (2.7; window
  `capability-reports.test.ts`).
- The Unix branches of the corrections: nothing was compiled or run on macOS (2.9).

## 7. Lines this spec amends

These lines landed with the first version of this file, before any code.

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

Added on 2026-11-16 with the regtest lab (3.15): the "Current state" paragraph naming
Emma's request; the `zap-lab` rule under "Manifest and admission"; the lab sentence
under gate 5; and the image approval ("Yes, download") under "Approved so far".

Other files:

- docs/adr/0006-payment-and-trust-boundaries.md: a dated amendment note; its rules
  stay.
- schemas/package.schema.json, `tipRecipient.pubkey` description: also the recipient of
  a package tip.
- README.md, apps/desktop/README.md, docs/ui/api-boundary.md and MODLOG.md describe the
  first slice as of 2026-11-15.

## 8. Open for Emma

Her decisions and her actions. Nothing here is done by an agent.

- **ZT10, the first real tip (approval gate 5).** One small tip to a friend whose
  provider supports zaps, by QR. Until then no real Lightning provider has been
  contacted, no real invoice has been shown and no real payment has been made. 3.11
  says what the report records.
- **A lab tip in the app window.** The lab (3.15) ran one real regtest tip without the
  window. The same tip through the lab build's window (`up.ps1`, `run-app.ps1`, tip the
  test account, `pay.ps1`) has not run: it needs someone at the window. No money and no
  outside party is involved.
- **Agents paying lab invoices.** AGENTS.md now says agents may run the lab and pay its
  invoices, as the coordinator's reading of her 2026-11-16 request. She can withdraw it.
- **TV9, an antivirus scan at install.** Not built. A real test trips Defender on her
  PC, so it cannot be tried without her.
- **Real `tipRecipients` keys.** Both real manifests have none, so no real package can
  be tipped; the package Tip button stays hidden. A key is added only from the
  creator's official source, with her approval.
- **What the local history keeps.** `zaps.json` stores the recipient, the provider
  domain and the payment hash for every mode. Should anonymous and private tips store
  less, or nothing?
- **The first real `fetch` download (approval gate 1).** It needs her approval like
  any other download. A `fetch` that downloads has never run.
- **Her view of the dialogs.** The plan dialog, checklist step 3 and the tip dialog
  have not been seen in a running window. Reading them is part of her visual review.
- **For her information, no decision asked.** A public zap request is signed by the
  identity key where it is held today (DPAPI or the login keychain), not in the vault
  that architecture 4.10 describes; no vault exists (3.5, ADR 0012).
