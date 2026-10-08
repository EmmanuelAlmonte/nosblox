# Remote signer (NIP-46) — milestone 2, phase 2

Owner: coordinator (Claude), decided 2026-10-08 with Emma. Extends
`docs/design/social-m2.md`; everything there still applies. Implementers
follow this exactly and ask the coordinator about anything it does not settle.

## Goal

A player can use their real Nostr identity in nosblox without the secret key
ever touching this PC. They paste a `bunker://` connection string from a signer
app (nsec.app, Amber, nsecBunker); nosblox asks the signer to sign every
follow, unfollow, profile and relay-list change.

Out of scope: `nostrconnect://` (client-initiated, needs a QR code), NIP-04/44
encryption through the signer, signer permission negotiation beyond NIP-46
defaults, multiple accounts.

## Decisions

| Topic | Decision | Why |
|---|---|---|
| Library | `nostr-connect =0.45.2` (rust-nostr, same release line as `nostr-sdk =0.45.4`) | Maintained NIP-46 client; includes an in-process remote signer for tests |
| Connection string | `bunker://<signer-pubkey>?relay=wss://…&secret=…` only | What nsec.app and Amber hand out; no QR dependency |
| Signer relays | Validated like social relays (`wss://`, loopback only when allowed), 1–4 relays | Same plaintext rule |
| Session key | nosblox generates a client key per connection; its secret is DPAPI-protected in `identity.json` exactly like a local key | Whoever holds it can ask the signer for signatures |
| Connect secret | Stored DPAPI-protected next to the session key. Each new session connects without it first; only if the signer refuses that connect does nosblox retry once with the stored secret | Signers differ: NIP-46 intends single use, but the rust-nostr reference signer requires the secret on every connect (found in the 2026-10-08 live test) |
| User pubkey | Asked from the signer at connect and stored; on every service start the signer's answer must match the stored pubkey, else `REMOTE_SIGNER_MISMATCH` | Detects a swapped signer |
| Timeouts | 60 s per signer request (the player may be approving on a phone); relay operations keep their own timeout | Human in the loop |
| Approval URLs (`auth_url`) | The signer may send an https URL for the player to approve in a browser. nosblox never opens it automatically: it shows the host and an Open button. The open command only accepts the exact URL most recently received from the connected signer, https only | A remote party must not be able to open arbitrary URLs |
| Backup | `export_backup` on a remote identity → `IDENTITY_REMOTE` ("Your key lives in your signer app") | Nothing to back up here |
| Remove | Deletes local state only; UI tells the player to revoke "nosblox" in the signer app | Revocation happens in the signer |

## Contract changes

- `IdentityKind::Remote` (`"remote"`). `LoadedIdentity::Remote(RemoteIdentity)`
  with `user: PublicKey`, `signer: PublicKey`, `relays: Vec<String>`,
  `client_keys: Keys`. `LoadedIdentity::keys()` stays `None` for remote; signing
  goes through the new `signer` module.
- `identity.json` v1 gains kind `"remote"` with `"remote": {"signer": "<hex>", "relays": [..]}`
  and `protectedSecret` = the protected client key. Local and read-only files
  are unchanged; existing files still load.
- New error codes: `INVALID_SIGNER_URI`, `REMOTE_SIGNER_UNREACHABLE` (timeout or
  no relay), `REMOTE_SIGNER_REJECTED` (player or signer refused),
  `REMOTE_SIGNER_MISMATCH`, `IDENTITY_REMOTE`.
- `signer.rs`: `enum EventSigner { Local(Keys), Remote(Arc<NostrConnect>) }`
  with `async fn sign(&self, unsigned: UnsignedEvent) -> Result<Event>`;
  `SocialService` signs every event through it and verifies the returned event
  (`verify()`, pubkey == owner, same kind/content/tags/created_at) before
  publishing. A signer that returns anything else → `REMOTE_SIGNER_MISMATCH`.
- `remote.rs`: `async fn connect(uri: &str, config: &SocialConfig, on_auth_url) -> Result<RemoteIdentity>`
  parses, validates, connects, fetches the user pubkey, and returns the identity
  for `IdentityStore::store_remote` (sync, DPAPI) to persist.

## Desktop

- Command `identity_connect_remote { uri }` → `IdentitySummary` (kind `remote`).
  Serialized with the other identity mutations.
- Tauri event `social://auth-url` with `{ host, url }` when the signer sends an
  approval URL; command `signer_open_auth_url { url }` opens it with the
  existing ShellExecute helper only if it equals the last received URL and is https.
- UI: a fifth option "Use a signer app" (paste field for the bunker string,
  password-type, cleared after submit) with a "Waiting for approval in your
  signer app…" state; an approval banner for auth URLs; kind label "Signer app";
  no Back up button for remote; Remove text adds "Also revoke nosblox in your
  signer app."

## Tasks

| ID | Owner | Scope | Depends on |
|---|---|---|---|
| S0 | Coordinator | Dependency, contract stubs, this doc | F1 merged |
| S1 | Codex | `remote.rs`, `signer.rs`, identity.rs remote storage, service signing, tests with `NostrConnectRemoteSigner` | S0 |
| S2 | Codex | UI: types, tauri.ts, mock, signer option, approval banner, tests | S0 |
| S3 | Codex | Tauri: commands, auth-url event and open command, tests | S1 |
| S4 | Coordinator | Review, merge, live test with an in-process signer and the real app | S2, S3 |
