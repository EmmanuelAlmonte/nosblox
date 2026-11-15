# ADR 0012: Dependencies and boundaries for capability reports and zap tips

Status: accepted (coordinator, 2026-11-15; Emma's choices of that day are quoted
below). For `docs/design/verification-and-tips.md`. Emma asked for mod verification
and zap tips on 2026-11-14.

## Decision 1: capability reports add no dependency

The analyser in `nosblox-core` (`inspect`) is hand-written, bounded and portable. It
reads PE import tables, Java class constant pools and nested archives, and reuses the
`zip` and `sevenz-rust2` crates core already has (ADR 0005). A PE or class-file
parsing crate (`goblin`, `object`, `cafebabe`) was rejected: each is a download for
parsers that read a few bounded tables.

## Decision 2: the zap client is written in Rust, in `nosblox-social`

Emma, 2026-11-15: "Yes, download" (the two crates below), then "Use the NDK", then,
after the comparison in the spec's section 3.14, "Yes, use Rust".

Direct dependencies of `nosblox-social`, exact lines:

```toml
tokio = { version = "1.53.2", features = ["rt", "time", "sync", "net", "io-util"] }
tokio-rustls = { version = "=0.26.6", default-features = false, features = ["ring"] }
rustls = { version = "=0.23.46", default-features = false, features = ["ring", "std"] }
webpki-roots = "=1.0.9"
httparse = "=1.10.1"
bech32 = "=0.12.0"
sha2 = "=0.10.9"
lightning-invoice = { version = "=0.34.2", default-features = false, features = ["std"] }
qrcode = { version = "=0.14.1", default-features = false }
```

| Crate | Purpose | New download |
|---|---|---|
| `tokio` `net`, `io-util` | TCP connect to the validated address; bounded reads | no |
| `tokio-rustls`, `rustls` | TLS for the one HTTPS request | no |
| `webpki-roots` | the bundled web roots, as the relay transport already uses | no |
| `httparse` | response status line and headers | no |
| `bech32` 0.12.0 | `lud06` decode and the `lnurl` tag | no |
| `sha2` | the description hash | no |
| `lightning-invoice` | parse a BOLT 11 invoice and verify its signature | yes |
| `qrcode` | the QR matrix of the verified invoice (no image features) | yes |

Downloaded on 2026-11-15, on the PC, with Emma's approval, from https://crates.io:
`lightning-invoice` 0.34.2, `lightning-types` 0.3.5, `bitcoin` 0.32.102, `bech32`
0.11.1, `secp256k1` 0.29.100, `bitcoin-units` 0.1.101, `base58ck` 0.1.101, `hex_lit`
0.1.1 and `qrcode` 0.14.1: nine crates, 792,575 bytes by the crates.io API.
`lightning-invoice` is maintained by the Lightning Dev Kit project
(https://github.com/lightningdevkit/rust-lightning). The Mac fetches the same nine
when it next builds; that is the same approval.

Lockfile record (`cargo fetch --target x86_64-pc-windows-msvc` in each workspace):
`Cargo.lock` and `apps/desktop/src-tauri/Cargo.lock` each gained exactly those nine
packages and the new edges of `nosblox-social`; two existing references became
versioned (`bech32 0.12.0`, `secp256k1 0.30.0`) because a second version of each now
exists. No other package, version or checksum changed. `cargo check -p nosblox-social
--offline --locked` passes; `cargo tree` shows `ring` as the only crypto provider and
`rustls` features `ring` and `std`. The OSV advisory database lists no advisory for
the nine crates at these versions (checked 2026-11-15).

A lesson recorded for the next lockfile change: resolving the desktop workspace with
`--offline` after adding packages silently downgraded ten unrelated entries (packages
for other platforms that are not in this PC's cache). Use `cargo fetch --target
x86_64-pc-windows-msvc` instead, then check that the diff holds only the intended
packages.

Rules for the TLS crates:

1. Never enable `default`, `aws_lc_rs`, `aws-lc-rs`, `fips` or `prefer-post-quantum`.
   Features unify across the build. With two crypto providers on, the relay
   transport's `ClientConfig::builder()` has no default provider and panics.
2. `tls12` stays off. Turning it on would also allow TLS 1.2 on every relay
   connection. The LNURL client is TLS 1.3 only; a provider without it fails with a
   fixed error.
3. The client builds its config with
   `ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))`
   and `with_protocol_versions(&[&rustls::version::TLS13])`, roots from
   `webpki_roots::TLS_SERVER_ROOTS`, no client certificate. It never calls
   `ClientConfig::builder()` and never uses a `dangerous()` verifier.

`rustls` security update (backlog row SEC1). `rustls` 0.23.45, which the relay
transport already used, had eight low or moderate advisories (GHSA-c8m5-c952-6cm4,
GHSA-h2v8-394m-p7vv, GHSA-vp88-798v-h67f, GHSA-w44r-93j7-qv28 and RUSTSEC-2026-0346
to 0349), all fixed in 0.23.46. Emma approved the download on 2026-11-15 ("Yes,
update it"): one crate, `rustls` 0.23.46, 386,227 bytes, from https://crates.io.
`cargo update -p rustls --precise 0.23.46` in each workspace changed only that
package's version and checksum in both lockfiles. The OSV database lists no advisory
for 0.23.46 (checked 2026-11-15). The relay transport and the zap client both use it.
The Mac fetches it when it next builds.

## Alternatives rejected

- **The NDK** (`@nostr-dev-kit/ndk`). Emma's decision after the comparison: newest
  release 2026-02-23 and no commits in the 90 days before 2026-11-15; it would run in
  the app window, which is limited to the app's own IPC and would need network access;
  it checks no invoice; it adds 71 npm packages (98,594,622 bytes unpacked, of which
  its bundle imports 16). Details in the spec's section 3.14.
- `reqwest` or `hyper`: not in the root lockfile (a download), and larger than one
  bounded `GET`. The address policy needs "resolve, validate, connect to that
  address" and "never follow a redirect", which a small client states directly.
- An invoice parser written in nosblox on `bech32` and `secp256k1`: possible without
  a download, but the invoice check is what stands between a hostile provider and the
  amount the player pays, so a maintained parser was preferred and approved.

## Boundaries this ADR records

- **Amends ADR 0006.** Its line "M1 neither signs this metadata nor creates keys,
  invoices or payments" and its "Deferred work" list no longer exclude LNURL
  requests, NIP-57 zap requests, invoices shown for payment from the player's own
  wallet, static capability reports and the trust UI. Its other rules stay.
- **Amends ADR 0007 in nothing.** The desktop's npm dependencies stay `react` and
  `react-dom`. The window still makes no network request and parses no payment data.
- **Departure from architecture 4.10, reported to Emma.** That design puts a local
  signing key in a hardened vault process and says "never DPAPI-only". No vault
  exists. A public zap request is signed by the identity key where it is held today
  (DPAPI on Windows, the login keychain on macOS), the same key that already signs
  profile, follow and invite events. This adds no new holder of the key. A NIP-46
  remote signer keeps the key off the PC, and an anonymous zap uses a one-time key.
- **Still not built:** NWC, a wallet vault, any wallet secret, any payment made by
  nosblox.

## Consequences

`nosblox-social` now makes HTTPS requests, only to Lightning providers, only after
the player has seen the provider's domain and pressed Continue. Core stays
network-free. The build gains the `bitcoin` crate tree for the invoice parser; it
compiles a second version of `secp256k1` and of `bech32` beside the ones `nostr`
uses.
