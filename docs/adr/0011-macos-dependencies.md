# ADR 0011: Dependencies for macOS

Status: accepted (coordinator, 2026-10-26) for `docs/design/macos.md` (MP0). Emma asked
for Windows and Mac play on 2026-10-26.

## Context

The BO2Rust port and the social features now also run on macOS (Apple Silicon). The
Windows forms use the `windows` crates (Job Objects, ACLs, DPAPI). The macOS forms need
a few system calls the standard library does not expose, and a place to keep the Nostr
secret key's protection at rest.

## Decision

- `libc` as a direct dependency of `nosblox-core`, `[target.'cfg(unix)'.dependencies]`
  only: `kill` (signal a process group, test whether it still has a member), `geteuid`
  (secret file owner, elevation check) and, on macOS, `proc_pidpath` (a recorded PID is
  signalled only while it still runs the planned executable). Already in both lockfiles
  as a transitive dependency.
- `security-framework` `=3.5.1` in `nosblox-social`, `[target.'cfg(target_os = "macos")'.dependencies]`
  only: read and create one generic password item in the login keychain (the identity
  wrapping key), and `SecRandomCopyBytes` for the key and nonces. New to both
  lockfiles; resolved offline from the Mac's existing cargo cache (3.5.1 and
  `security-framework-sys` 2.15.0), so nothing was downloaded. Windows builds never
  fetch it.
- `core-foundation` `=0.10.1`, macOS only: the `CFData` value of that item. The item
  is added with `SecItemAdd` alone (never "add or update"), so a wrapping key that
  protects a stored identity is never overwritten. Already a dependency of
  `security-framework` and in the desktop lockfile.
- `chacha20poly1305` as a direct dependency of `nosblox-social`, macOS only: encrypt
  the secret key with the keychain's wrapping key (XChaCha20-Poly1305). Already locked
  through `nostr`; the same version is used.

## Alternatives rejected

- A `0600` file holding the raw secret key: simpler, but weaker than DPAPI on Windows
  (any copy of the file is the key). The keychain keeps the wrapping key out of the
  data folder, as DPAPI does.
- `nix` for signals: a larger API surface than the four calls needed.
- `keyring`: wraps several back ends; nosblox needs one item on one platform.

## Consequences

Windows builds and lockfile entries for Windows are unchanged apart from the lockfile
recording the macOS-only packages. Unsigned macOS rebuilds may make the system ask
once to allow keychain access to the item; that answer is Emma's.
