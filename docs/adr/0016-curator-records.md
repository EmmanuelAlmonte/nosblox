# ADR 0016: Offline curator record signatures

Date: 2026-11-28. Local slice of verification-and-tips.md section 2.11.

Core checks raw NIP-01 events using the already-locked secp256k1 0.30.0
with default features disabled and only `alloc`. This adds one dependency edge
and no package. sha2 and serde_json already provide hashing and compact event
serialization. The existing serde_json raw_value feature preserves duplicate
members and the original event byte bounds until envelope decoding. The desktop dependency graph does not change.

Core uses only a verification context and public keys pinned in the catalog.
Signing exists only in synthetic tests. Core does not depend on nostr, open a
socket, fetch, publish, hold a secret key, or treat event values as paths or commands.
A derived facts file would be forgeable and would create a second writer; checking
in social would leave the CLI gate without a verifier. Handwritten Schnorr and a
new cryptography package were rejected.

Every store read checks the raw envelopes. Import holds Engine's operation lock,
checks the complete input before writing, checks candidate bytes with the same
reader rules, writes atomically, and reloads. Invalid bytes refuse use. Positive
facts need an active key, the exact profile, a matching catalog pin and time policy.
Curator revocations are a terminal union, including retired keys and unlisted hashes.
The hook is only in TrustStore::check_hashes. Removal and rollback remain available.

Records never raise evidence levels, grant consent, or remove local blocks. No
curator key or record is shipped. Real keys require Emma's source and approval.
Conformance tests compare deterministic core signatures with nostr 0.45.5 and
cached BIP-340 vectors from libsecp256k1 (MIT; authors credited in the test).

Review budget: one independent high-risk review, one standard review, one fix
round and a coordinator recheck on Mac and Windows. Network and Windows checks
that cannot run in this lane are handed to the coordinator, with no claim of
live acceptance. This ADR authorizes no download or other approval gate.


Fix round 1 (2026-11-28): every envelope bound has a separately re-signed negative
control. Tag-name reads remain total even if the empty-tag check regresses. The
latest positive record is selected before acceptance, so a newer skipped record
hides an older one. Every bundled record rejects verdict words, including a
revocation reason. The gate separately tests unknown, verifier-only and retired
keys. The item view projects signed records for package-scoped hashes from all
pins, accepted user-file hashes and bounded installed/runtime records; no private
path enters that projection. A broken projection becomes an unreadable notice.
`check-records` reports an unreadable store without failing the independent input
check; import still refuses the damaged store. Evidence computes record outcomes
once per evidence value. Hex decoding uses `as_chunks::<2>()`, available on the
Mac's Rust 1.95, for compatibility with the coordinator's Rust 1.99 lint.
