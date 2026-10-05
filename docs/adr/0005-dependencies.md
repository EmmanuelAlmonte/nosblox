# ADR 0005: Minimal dependencies and archive readers

Status: implemented. Date checked: 2026-10-05.

| Direct dependency | Purpose | Rationale |
|---|---|---|
| serde 1.0.229 | Strict typed JSON, ledger/package serialization | Established crate; deny unknown fields |
| serde_json 1.0.151 | Local JSON documents and CLI reports | Established serde format; bounded file reads |
| sha2 0.10.9 | Artifact, executable, member and pre/post-image SHA-256 | Established pure Rust hashing; streaming executable reads |
| clap 4.6.7 | CLI arguments and explicit confirmation flags | Established parser; no shell command construction |
| windows 0.58.0 | Job Objects, process handles, file/version resources and Documents known folder | Typed Windows API bindings behind cfg(windows) |
| sevenz-rust2 0.23.0 | Maintained .7z decoding | Required by real SKSE distribution; pure Rust, defaults disabled, compression enabled only for synthetic test archives |
| zip 8.6.0 | SkyCraft ZIP decoding and synthetic ZIP fixtures | Maintained ZIP reader; defaults disabled, only deflate backend enabled |

serde is also used by CLI serialization; the others live only where needed.
The continuation enables cached EventLog, ProcessStatus and SystemInformation
features of the same windows crate for stable Kernel-General boot evidence,
full-image process inventory and a trusted Windows directory. No dependency or
toolchain download was required. Noninheriting CreateProcess helpers replace
implicit standard-library handle inheritance for keeper and metadata/download spawns.
Cargo.lock pins the complete dependency graph. No HTTP framework, service,
database, UI, schema-engine runtime or process-killing library is added. JSON
Schema was independently checked with the already-installed Python jsonschema
package; that package is not a nosblox runtime dependency.

The Windows-provided curl executable handles an explicitly approved direct HTTPS
artifact using separate arguments, HTTPS-only redirects and exact-size/hash
verification. Manual components never use it. Missing system tools produce an
error; nosblox does not install a toolchain/system component.

Emma approved fetching the maintained .7z crate and separately approved the ZIP
crate. The two required uncached archive dependencies are lzma-rust2 and
typed-path. All other resolved packages were already cached. Before fetching,
official crates.io metadata supplied sizes and Cargo checksums; actual bytes
were compared. No executable artifact from Nexus was downloaded.

| Newly acquired crate | Exact bytes | SHA-256 | Official source |
|---|---:|---|---|
| sevenz-rust2-0.23.0.crate | 1,011,677 | 0a4f883677093690e91fef8ae81fad8bce9e2c3a079b61054f05ce0d3ecf681e | https://crates.io/api/v1/crates/sevenz-rust2/0.23.0/download |
| zip-8.6.0.crate | 149,622 | 2d04a6b5381502aa6087c94c669499eb1602eb9c5e8198e534de571f7154809b | https://crates.io/api/v1/crates/zip/8.6.0/download |
| lzma-rust2-0.21.0.crate | 183,444 | fde178a3caf126c440fa15628147772d8ee590a39477d711353fbe2e58a73a5b | https://crates.io/api/v1/crates/lzma-rust2/0.21.0/download |
| typed-path-0.12.3.crate | 112,964 | 8e28f89b80c87b8fb0cf04ab448d5dd0dd0ade2f8891bae878de66a75a28600e | https://crates.io/api/v1/crates/typed-path/0.12.3/download |

Archive preflight bounds entry/header/decoded-size metadata before allocating
library outputs; the maintained crate does the decoding. Unsafe convenience
extraction into a game folder is not used. Code does not fall back to unverified
system archive commands.
