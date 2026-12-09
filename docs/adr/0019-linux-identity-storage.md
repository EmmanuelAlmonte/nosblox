# ADR 0019: Linux identity storage

Linux stores its social data under an absolute `XDG_DATA_HOME`, or
`~/.local/share` if that setting is absent or relative. The existing
`nosblox/social/identity.json` schema stays the same. Windows DPAPI and the macOS
login keychain are unchanged.

Each protected Linux secret is encrypted with XChaCha20-Poly1305 under a new
random wrapping key. The desktop Secret Service holds that key; the local file
contains only an encrypted blob with a format marker, lookup ID and nonce. The
app exchanges the wrapping key with Secret Service over an encrypted session.
Linux-only dependencies are `secret-service` 5.2.0, `getrandom` 0.4.3 and the
existing `chacha20poly1305` 0.10.1.

An unavailable or locked keyring can be unlocked and retried. A malformed
blob or missing wrapping key cannot decrypt an identity. There is no plaintext
fallback. The real Secret Service round-trip test is opt-in and requires a
disposable desktop keyring; do not run it against a user's keyring.
