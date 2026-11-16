# ADR 0013: A regtest Lightning lab and a lab build for testing zap tips

Status: accepted (coordinator, 2026-11-16). Emma's request of that day: "Can't we set
up a proper test environment using Lightning Network testnet accounts, wallets, and
nodes?" and "permanently set up the test accounts and necessary Lightning
infrastructure so we can test real transactions in a controlled environment and
eventually validate the same functionality in production." For
`docs/design/verification-and-tips.md` section 3.15.

## Context

The first slice of zap tips was tested with fixtures only: loopback sockets, a
synthetic CA and invoices signed in the tests. No real node made an invoice and no
payment ran. The only real test planned was Emma's first mainnet tip (ZT10).

The shipped client is closed on purpose (spec 3.3, 3.6): mainnet invoices only, public
addresses only, the bundled web roots only, and no environment variable or build
profile reaches it. A test network cannot be reached by setting something at run time,
and that must stay true for the app people use.

## Decision 1: regtest on this PC, not a public test network

- Regtest: Bitcoin Core and two LND nodes in Docker, one funded channel. Real
  programs, real invoices, real payments, coins without value, no third party, no
  account, no faucet. It can be reset and repeated.
- Public testnet or signet: depends on other people's nodes, a faucet and a hosted
  provider that supports zaps there. None is under our control, and contacting them
  is contacting an outside provider.

Images, pinned by tag and index digest (sizes are the compressed `linux/amd64` image,
read from Docker Hub on 2026-11-16 without pulling):

| Image | Bytes | Source |
|---|---|---|
| `bitcoin/bitcoin:32.1@sha256:d2454aaf2ff4ce1ebbc49f4aa05ed044c907b849a80a3f4c0ad23e488e50bbe0` | 103,488,605 | `https://hub.docker.com/r/bitcoin/bitcoin` (built by Bitcoin Core contributors from the release binaries; it is not a release channel of the Bitcoin Core project itself) |
| `lightninglabs/lnd:v0.21.8-beta@sha256:f17b2944b1b76396cccbe58feac469b6cefb5f407557ac77f0880f136fb935f9` | 62,510,199 | `https://hub.docker.com/r/lightninglabs/lnd` (Lightning Labs, the authors of LND) |

Each is a download and needs Emma's approval (gate 1). Docker Desktop was already
installed; nothing else is installed.

## Decision 2: the provider is our own small server

The LNURL-pay and NIP-57 provider is `crates/nosblox-social/examples/lab_provider.rs`:
an example of the crate, built from crates already in the lockfile, never part of the
library or the app. It asks `lnd-recipient` for a real invoice and publishes a signed
receipt when that node reports the invoice settled.

Rejected for now: a third-party provider (LNbits with its pay-link extension was
looked at). It is a much larger download, installs extensions from the network when
it runs, and needs an admin account set up through its API. The cost of our choice is
stated in the spec: a lab run does not prove that a third-party provider works. That
stays with the first real tip (ZT10). A third-party provider can be added to the lab
later as its own row.

## Decision 3: a lab build, chosen at compile time

The cargo feature `zap-lab` (off by default) replaces the production LNURL client with
the lab client. It never adds to it:

- regtest invoices only;
- one name, `pay.nosblox-lab.test`, resolved without DNS to `127.0.0.1`, and that
  address alone;
- one root, the lab CA file; no file means no root; never the bundled web roots.

Rejected: an environment variable or a setting in a normal build. The spec forbids it
for a stated reason: the app in daily use on the Mac is a debug build, so anything a
debug build honours at run time is reachable in the real app.

The lab CA permits only the lab name (name constraint), its private key is deleted
after the provider certificate is signed, and it is never added to the system store.
The hosts file is not changed.

The lab build also refuses to start its social service without the lab's own data
folder (named `app-data`, beside the lab CA file) and relays on `127.0.0.1`, and its
relay transport refuses every other relay URL whatever list it is given. The window
labels it as a test network. It is a debug build only (a release build with the
feature does not compile) and Windows only for now: on macOS it would share the
real app's login-keychain item.

An independent review on 2026-11-16 found the first version less closed than this
text claimed (public relays could be added in the lab window; the lab rule followed
the desktop's own feature flag; a release lab build would have used the real CLI data
folder; the lab app saw the real Steam library). The rules above are the corrections.

## Decision 4: nosblox still never pays

`lnd-payer` stands in for the player's wallet. `lab/lightning/pay.ps1` tells it to pay
and refuses any invoice that is not a regtest one. No wallet, key or payment code is
added to a nosblox crate's `src`. ADR 0006 is unchanged.

## Consequences

- The whole flow can be run with real nodes, by an agent, as often as needed, without
  money and without contacting anyone.
- Two builds exist. The release and the daily build are unchanged and are checked by
  tests to be so (rows ZL1 and ZL2). A lab build must never be given to anyone.
- New dependencies: none in any `Cargo.lock`. Two Docker images.
- Not covered by the lab: a third-party provider, the bundled web roots, mainnet, a
  phone wallet. ZT10 stays open.
- Measured on 2026-11-16: LND 0.21.8-beta runs against Bitcoin Core 32.1 in regtest,
  and one 21-sat tip ran end to end (spec row ZL5).
