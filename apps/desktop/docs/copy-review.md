# UI copy review

Emma reviewed the native layout and flow on 2026-10-05: they look right, with no
structural changes requested. Subsequent edits are copy, affected tests and docs.
The existing unused rules panel was removed as explicitly requested. Mock mode
appears once in the persistent badge; its tooltip and the dev scenario controls
explain static recon and simulation. Fake QR illustrations retain their required
example/non-invoice labels. Fake npubs/domains/link identifiers remain obviously
fake data, not claims about real identities or payment providers.

## Requested changes

| Location | Removed / old copy | Result |
|---|---|---|
| Friends visibility | “Zaps never add friends or publish your friends list…” | “Private: only you see your friends list. Published: your friends list is public on Nostr.” |
| Public tip disclosure | Generic npub/package disclosure plus friendship-rule sentence | “Public: anyone can see that you tipped {recipients} {amount} sats for {package}, along with your comment.” Actual names, total and package are supplied to both draft and confirmation. |
| Friends rail secondary panel | “Tips, never tickets”, unlock/rank/friendship rules | Removed; no recent-tip data is available through this API. |
| Routing hint | Confirmation/PC authority rule explanation | “Send larger tips to your phone or ask for Windows Hello.” |
| Library hint | “Static recon fixtures. No detection ran. Detection is not proof of ownership.” | “Your games from Steam and the Microsoft Store.” |
| Missing-game errors | Ownership disclaimer and unnamed required game | “Install {game}, then check again.” SkyCraft names Skyrim Special Edition. |
| Discover | Ownership-attestation line, mock banner and ranking footer | Removed. |
| Cards/pages | “· example” suffixes and metadata example labels | Removed from display. Fixtures remain marked in source; unknown licences/hashes say Not provided. |

## Additional policy/disclaimer scan

Scanned App, screens, components, displayed fixture fields, policy copy and API
messages for “never”, “does not”, “cannot”, “No…” and mock/example disclaimers.
Code comments and docs retain the actual product rules. The following on-screen
statements were removed or changed because they described implementation or rules
rather than helping an action:

| Old on-screen statement | Replacement / disposition |
|---|---|
| “No games, files, wallets or network are accessed.” | Central badge tooltip only. |
| “All packages are free. Tips never unlock content or affect discovery order.” | Removed secondary rail panel. Free badge remains useful catalog metadata. |
| “It never implies friendship.” | Removed with panel; social state remains independent of tips. |
| “Every payment needs a confirmation…” in Settings | “Choose how to pay tips and set your default.” Confirmation still enforced. |
| “nosblox cannot verify wallet isolation.” | Keep actionable sub-wallet recommendation; verification limits remain in docs. |
| “No key exists… No secret input is requested.” | “Approve signing requests with Windows Hello.” No secret field was introduced. |
| “No network is connected. These domains are examples.” | “Choose the relays for your account.” Domains remain .example.invalid. |
| “No signer, key or vault was accessed.” | “Identity setup preview.” |
| “No network was used / No real link, token or session…” | Invite action/result copy only. No real signaling was added. |
| “No scan ran here. Trust labels are example evidence.” | Removed product hint; badge/dev fixtures explain simulation. |
| “Trust labels describe evidence. All labels… illustrative.” | Removed duplicate mock notice; trust labels remain evidence vocabulary. |
| “It does not write into the original game.” | Port detail describes use of installed content; plan says original game stays in place. |
| “No server, client or build runs here.” | “Host and join on this PC using loopback.” Mock explanation stays in badge. |
| “No publishing or download link.” | “Local package.” |
| “This plan performs no real writes.” | Removed duplicate mock notice. Plan still lists adds, overwrites and external state. |
| “Mock mode does not open a file picker or read any file.” | “Choose the Nexus file for this game version.” Existing placeholder action retained. |
| “No file was read. Real artifact pin unresolved.” | “File checked.” This remains a mock result; real pins remain unresolved in docs. |
| “No game was started.” | “Playing.” This is a fixture session, explained by badge/dev controls. |
| “No wallet or Windows Hello was accessed.” | “Paid. Payment proof checked.” Result is simulated; no wallet/Hello implementation added. |
| “No message was sent.” | “Invoices sent to your phone. Pay each recipient there.” Result is simulated. |
| “No wallet opened and nothing copied.” | “Invoice ready for lightning: / copy.” No wallet or clipboard action added. |
| “No payment or receipt was checked. No split payment is claimed.” | Removed extra QR-result disclaimer. Sequential invoice labels remain. |
| “These codes cannot be paid.” | Removed repetition; the code itself is labelled “Example code, not a real invoice”. |
| “Packages never contain game files.” | Removed Create policy sentence; unchanged rule remains documented. |

Useful negative statements are retained when they explain a state, a consequence,
or a payment choice: no matching packages, no installed packages, package not
found, not ready to launch, no comment, no public receipt for private tips, blocked
release with a remedy, and the fake QR’s non-invoice label. Runtime-download code
escaping install-time checks remains in capabilities because it informs install
approval. World/account/save retention remains in uninstall confirmation because
it determines what the user chooses to remove. No styling or flow redesign.

## Enforcement and validation

Public disclosure tests check actual recipients/amount/package/comment text and
reject friendship wording. Anonymous/private tests keep short factual text.
Additional business tests prove payments leave friends/privacy/invites and catalog
order/trust unchanged; disconnected wallets do not gate install/launch; detection
records contain no ownership grant and do not mutate catalog attestations.
Split math, stricter routing, explicit preparation/confirmation consumption, caps
and lifecycle state-machine checks are retained. ADR 0006 and docs/ui/states.md
document the rules outside the product UI.
