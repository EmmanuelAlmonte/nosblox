# ADR 0006: Payment and trust boundaries

Status: accepted boundaries; only local admission controls implemented in M1.
Date: 2026-10-05. Canonical design: sections 4.10, 4.11, 5, 6 and 8 items 7-8.

Amended 2026-11-15 by ADR 0012 (Emma's request of 2026-11-14;
docs/design/verification-and-tips.md). "M1 neither signs this metadata nor creates
keys, invoices or payments" and the "Deferred work" list no longer exclude: LNURL
requests, NIP-57 zap requests, invoices shown for payment from the player's own
wallet, static capability reports and the trust UI that shows them. Everything else
here stays in force, in particular: tips are voluntary and never gate anything; no
payment or wallet API is reachable from games, mods, ports, port-sdk or deep links;
nosblox holds no funds and no wallet secret (no NWC, no vault); zaps never affect
ranking, trust, friends or invites; approval is consent and no level means
malware-free. "Deferred work" is also stale about Nostr networking and port
execution, which later milestones built.
Reference SHA-256: ae47864fdac9032e3d73c32790bb945bc6767bf720ee74fabff61e368c1b77e0.

## Payments remain outside package execution

Tips are voluntary. Manifests cannot impose prices, paywalls, purchases, unlocks
or licence keys. Installation and launch never inspect payment state. Optional
tipRecipients are attribution data: public-key syntax, weight and role only.
M1 neither signs this metadata nor creates keys, invoices or payments.

Future payment methods are optional and combinable. QR/device payment,
send-to-device, lightning/copy and capped NWC connections cannot be made mandatory.
Every payment requires explicit confirmation showing recipient, amount and source.
Routing and allowance rules cannot skip that confirmation. The launcher holds no
funds. Zaps cannot determine catalog ranking, trust, friendships, invite rights or
recommendations; any totals are only clearly labelled social information.

Desktop copy follows these boundaries without repeating product rules on screen.
Friends-list privacy copy describes the selected visibility. Public-tip disclosure
names the recipients, amount and package; it makes no friendship claim. Detection
records describe installations, never verify ownership or grant entitlements.
The mock shell keeps these rules in API/policy tests and
[its state documentation](../ui/states.md), with mock explanations confined to
the persistent badge and development scenario controls. No M1 behavior changes.

No payment or wallet API may be reachable from games, mods, ports, port-sdk or
deep links. Games cannot open a payment panel or supply recipients. Deep links may
open records, never payment dialogs. A future tip panel belongs to nosblox's own
window, opened by the user, outside injected game code.

Secrets never enter game arguments, environment, inherited handles or working
files. A future vault is a separate hardened process: no secret-return API,
Hello/passphrase wrapping rather than DPAPI alone, explicit payment presence and
vault-enforced caps. NWC uses NIP-44 and pay_invoice only; no method implemented
here. Same-user native code is not sandboxed by the current launch controls.

## Exact bytes and local consent

M1 pins archive and member bytes. Native archives and executable/plugin members
require explicit local approval by SHA-256, recorded with size, original name,
source and time in the data directory. Changed hashes require fresh approval.
Approval means consent to these bytes, never a safety or malware-free verdict.
Identical bytes may retain approval under another descriptive name/source.

A strict local blocklist is checked before install/replay and every launch,
including all declared archives and deployed members. A revoked hash blocks those
actions and offers uninstall/restore, which does not need renewed approval.
Approval and blocklist files are local same-user records, not external
attestations or tamper-proof evidence.
Launch rechecks consent/revocation after user confirmation and again after keeper
readiness before resuming the assigned suspended loader. A pre-resume refusal
disposes only that newly created suspended root; it never terminates a running game.

Manifest self-claims such as safe, scanned, verified, malwareFree and trust levels
are prohibited recursively. Trust levels must report external evidence for an
exact artifact, named check/reviewer, date and outcome. They never mean malware-free.

## Process and runtime boundaries

The supervisor refuses elevation, supplies an explicit environment allowlist and
inherits no handles. Keeper and metadata/download helpers also use explicit
environment blocks and noninheriting CreateProcess calls. Deployment requires
unelevated write access and never requests elevation.

SkyCraft declares runtime downloads: Prism fetches Minecraft, Fabric and Java.
Those bytes escape install-time pins/checks. Explorer-launched Prism/Minecraft
remain outside the loader Job. The launcher never kills processes by name.

## Deferred work

No LNURL, NWC, vault, zaps, Nostr networking, online revocation, antivirus,
capability/dependency scanning, reproducible-build service, trust UI or port
execution is implemented. Future evidence-based layers remain separate from
today's hash-consent gate. Native passthrough plugins execute as the current user;
scrubbed environment, Job tracking and pins do not provide a sandbox.
