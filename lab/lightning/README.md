# nosblox Lightning lab (regtest)

A private Lightning network on this PC, for testing tips end to end with
coins that have no value. Spec: `docs/design/verification-and-tips.md` 3.15.

Run the scripts from this folder in PowerShell (5.1 or 7). No admin rights.
On macOS, use `lab.sh` instead (see "On macOS" below).

## What is real

- A real `bitcoind` and two real LND nodes, in Docker.
- A real channel between the two nodes.
- Real invoices, made by LND.
- Real Lightning payments, from the payer node.
- Real signed zap receipts (kind 9735), on a relay on this PC.

## What is not

- The coins are regtest coins. They have no value.
- The provider is our own small server. A pass here does not prove that a
  third-party provider works with nosblox.
- A phone wallet cannot pay a regtest invoice. `pay.ps1` pays instead.
- nosblox never pays. The lab build only shows the invoice.

## First time

1. Start Docker Desktop.
2. Get approval for the two image downloads (AGENTS.md, gate 1). `up.ps1`
   lists them and stops when they are missing.
3. Download and start:

```powershell
.\up.ps1 -Pull
```

`up.ps1` makes the lab folder and its certificate, starts the containers,
mines 101 blocks, funds the payer node, opens a 1,000,000 sat channel and
starts the provider. It ends with the status.

## Every day

```powershell
.\up.ps1        # start (skips what is already done)
.\run-app.ps1   # the lab build of the app; stays open
.\pay.ps1       # pay the newest unpaid invoice
.\status.ps1    # what is running
.\down.ps1      # stop; nothing is deleted
```

To tip: in the lab app, add the test account as a friend, tip it, and when
the invoice shows, run `pay.ps1`. A zap then shows "Receipt seen".

## Check without the app

```powershell
.\check.ps1            # the provider answers the lab build's own client
.\check.ps1 -Sats 21   # invoice, payment and receipt, in one go
```

## Test accounts

- Recipient: `tips@pay.nosblox-lab.test`. Its npub is printed by
  `setup.ps1` and `status.ps1`.
- Payer: the second LND node. It has no Nostr account.
- You: whatever identity you make in the lab app. It is kept apart from
  your real nosblox data.

The keys in `keys.json` are throwaway keys for this lab only.

## Where files live

Lab folder: `%LOCALAPPDATA%\nosblox-lab` (or `NOSBLOX_LAB_DIR`).

| Name | What |
|---|---|
| `ca.der`, `provider.cert.der`, `provider.key.der` | the lab's own TLS certificate |
| `keys.json` | the two test Nostr keys |
| `app-data\` | the lab app's data |
| `steam-empty\` | the empty Steam folder the lab app is given |
| `logs\provider.log` | one line per request |
| `run\provider.pid` | the provider's process id |

Chain, wallets and channel live in Docker volumes named `nosblox-lab-*`.
Nothing is written to the repository, the hosts file or the Windows
certificate store.

## Limits

- Tips above about 980,000 sats fail: the channel holds 1,000,000 sats and
  keeps a reserve.
- An unpaid invoice expires after 10 minutes.
- The provider needs ports 443 and 7447 on `127.0.0.1` to be free.
- The relay keeps events in memory. Stopping the provider empties it.
- The relay on port 7447 has no sign-in. Any program on this PC can read
  and write it.
- The containers start again with Docker (`restart: unless-stopped`) until
  you run `down.ps1`.
- The lab app sees no games: it gets an empty Steam folder. It is for tips
  only.
- `pay.ps1` with no invoice pays the newest open invoice, whoever asked
  for it. `pay.ps1 -Show` prints it and pays nothing.
- The lab app (`run-app.ps1`) is Windows only. On macOS a lab build of the app
  would share the real app's login-keychain item, so `lab.sh run-app` refuses.

## Reset

```powershell
.\reset.ps1                 # shows what would be removed
.\reset.ps1 -Yes            # chain, channel, certificate, logs
.\reset.ps1 -Yes -AppData   # also the lab app's data and the test keys
```

After a reset, run `up.ps1` again. `reset.ps1` refuses when the lab app's
data holds a deployment record: uninstall that in the lab app first.

## On macOS

`lab.sh` is the shell form of the scripts above, with the same steps and refusals.
No root. Docker comes from colima (`colima start`); set `DOCKER_CONFIG` if your
Docker CLI config needs it (on Emma's Mac: `~/.docker-nosblox`).

```sh
./lab.sh up              # setup when needed, containers, channel, provider
./lab.sh check --sats 21 # invoice, payment and receipt, in one go
./lab.sh pay [--show] [INVOICE]
./lab.sh status
./lab.sh down
./lab.sh reset [--yes] [--app-data]
```

Differences from Windows:

- Lab folder: `~/Library/Application Support/nosblox-lab` (or `NOSBLOX_LAB_DIR`),
  mode 700.
- The provider listens on `127.0.0.1:8443`, not 443: macOS lets a program that is
  not root listen below 1024 only on the wildcard address, and the provider must
  listen on loopback alone. A lab build dials 8443 off Windows
  (`zap_lab::LAB_HTTPS_PORT`); the URL, Host header and TLS name are unchanged.
- OpenSSL is the one on `PATH` (Homebrew's on Emma's Mac).
- `run-app` refuses (keychain, above). `check` covers the whole exchange without
  the window.
