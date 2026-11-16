# Research: how trustworthy catalogs vet content, and what nosblox can honestly verify

Date checked for every source: 2026-11-16. Web reading only; no downloads, sign-ins or API keys.

Evidence labels used below:

- **[P]** I fetched and read the primary page.
- **[S]** Search-result summary or secondary source only. Not read at the primary page. The URLs given for [S] claims are candidate sources taken from search results; I have not confirmed that each page carries the claim.
- **[I]** My inference. No source states it.
- **UNRESOLVED**: I could not confirm it.

All cost and effort figures in section 4 are **my estimates**, not sourced.

---

## 0. Bottom line

- Nobody serious claims "safe". The best catalogs (Flathub, F-Droid, winget, PyPI) combine four things: pinned sources, automated checks, human review, and fast takedown. Each one says verification shows *who* or *how*, not *benign*.
- Mod hubs with malware scanning still shipped malware:
  - fractureiser (2023) came through compromised uploader accounts, and CurseForge said the malware evaded commercial antivirus.
  - Modrinth's "Windows Borderless" (2024) was approved clean, then pushed malicious updates.
  - Both cases support nosblox's existing rules: per-hash approval, and new hashes need new approval. Never auto-follow updates.
- Provenance (SLSA, GitHub attestations, Sigstore) and reproducible builds prove where bytes came from and that they match a source. xz (2024) shows the source itself can be malicious.
- A small project can honestly verify:
  - pins and hashes
  - provenance signatures
  - reproducibility it ran itself
  - licence files
  - static capability facts
- Everything else is human judgment or a third-party signal, and must be labelled that way.

---

## 1. How established catalogs vet content

### 1.1 Flathub (Linux apps)

- **[P]** Safety layers (blog post of 2025-02-21):
  - Human review against published requirements.
  - Builds on Flathub's own infrastructure with no network access.
  - Sources pinned by checksum, mirrored, and the manifest published.
  - A linter blocks dangerous permissions and bare git branches.
  - Flatpak sandbox with portals.
  - Review of static-permission changes on update.
  - The ability to remove, revert or block apps.
- **[P]** What it does not promise: it says it expects to catch "the vast majority" of issues, not all of them. It names weaker spots: about 6% of apps use `extra-data` (opaque binaries), and direct uploads from partners rely partly on the partner's own CI.
  - https://docs.flathub.org/blog/app-safety-layered-approach-source-to-user
- **[P]** The "Verified" badge means the app is published by the original developer or an authorized party. It is checked by a token at a well-known URL, a DNS TXT record, or code-host login. It is identity, not safety.
  - https://docs.flathub.org/docs/for-app-authors/verification
- **[S]** Requirements: apps must not be misleading or malicious, and broad permissions must be justified.
  - https://docs.flathub.org/docs/for-app-authors/requirements
- **Lesson for nosblox:** "Verified" bound to a narrow, checkable fact is the honest-badge model.

### 1.2 F-Droid (Android)

- **[S]** Inclusion policy:
  - Builds from public source on F-Droid infrastructure with a fully free toolchain.
  - Prebuilt binaries are mostly disallowed.
  - Proprietary tracking or ads SDKs are forbidden.
  - Apps that fail to rebuild are rejected.
  - https://www.f-droid.org/en/docs/Inclusion_Policy/
- **[S]** Anti-features: warning labels (ads, tracking, known vulnerability, and others) that *disclose* without necessarily excluding the app. Users can hide flagged apps. The list on the live page may differ from cached copies; check it before copying the vocabulary.
  - https://f-droid.org/en/docs/Anti-Features/
- **[P]** Reproducible builds:
  - F-Droid rebuilds the app, copies the upstream signature onto its own unsigned build, and checks that it verifies. If it does, it publishes the developer-signed APK.
  - A Verification Server lets third parties confirm builds.
  - Known breakers: NDK builds, timestamps, build paths, ZIP ordering, nondeterministic tools (R8), and the CPU core count.
  - It calls "trusting trust" (diverse double-compiling) a hard, long-term goal.
  - https://f-droid.org/en/docs/Reproducible_Builds/
- **Lesson:** "Anti-features" (neutral, factual disclosure labels) map directly onto nosblox capability reports.

### 1.3 winget (Windows Package Manager community repo)

- **[P]** Each pull request goes through an automated pipeline, then a moderator approves:
  - Manifest schema checks.
  - The SHA-256 must match the installer URL.
  - HTTPS only, and the installer domain must be the publisher's own (no redirectors).
  - URL reputation.
  - An "Installers Scan" through several antivirus engines.
  - Dynamic install and uninstall tests with a Microsoft Defender scan.
  - Content-policy labels.
- **[P]** On antivirus flags: Microsoft first asks the vendor whether it is a false positive. If the vendor cannot decide, the package is rejected, including legitimate low-level or debug tools.
- **[P]** Expectations wording says the installer and app are "virus free". That is a submitter expectation, not a platform guarantee. Microsoft also reserves the right to refuse any submission.
  - https://learn.microsoft.com/en-us/windows/package-manager/package/repository (page updated 2026-07-14)
- **Lesson:** Hash plus official-domain pinning is cheap and strong. Antivirus gating throws out legitimate low-level tools [P]. **[I]** Game mods and loaders (for example SKSE-style DLL injection) likely look like PUA (potentially unwanted applications) too.

### 1.4 Homebrew casks (macOS)

- **[P]** Rules:
  - Downloads must come from the developer or a source the developer endorses.
  - Executables must pass Homebrew's Gatekeeper checks.
  - Nothing may require disabling SIP or Gatekeeper.
  - Notability thresholds apply. **[S]** Repos under 30 days old are normally ineligible (search summary only).
  - Malware removal needs evidence naming the exact file, version and checksum.
  - https://docs.brew.sh/Acceptable-Casks
- **[S]** Homebrew 5.0.0 deprecated unsigned or unnotarized casks, with removal around September 2026. The exact date and outcome are **UNRESOLVED**: the official page I read does not mention notarization.
  - https://workbrew.com/blog/what-homebrew-5-0-0-means-for-your-mac-fleet

### 1.5 Scoop (Windows)

- **[S]** The Main bucket has inclusion criteria, and Extras holds what doesn't meet them. Manifests carry hashes, and `checkver`/`autoupdate` regenerate them automatically.
  - https://github.com/lukesampson/scoop/wiki/App-Manifest-Autoupdate
- Exact review criteria: **UNRESOLVED** (the wiki page was not read).
- **[I]** Autoupdate that regenerates hashes from upstream turns "hash pinned" into "whatever upstream serves now". nosblox should not copy that pattern.

### 1.6 Debian

- **[S]** Web of trust:
  - Uploads must be signed by a key in the Debian developer or maintainer keyrings. New members are admitted through nm.debian.org.
  - Archive Release files are signed by FTP-master role keys.
  - apt verifies the archive signature, not a per-package review.
- Sources are partly old (2009–2010), so current keyring detail is **UNRESOLVED**.
  - https://wiki.debian.org/DebianMaintainer
  - https://manpages.debian.org/unstable/apt/apt-secure.8.en.html
- **Lesson:** Trust here comes from vetted *people* with keys, and it scales with many volunteers. A one-person project cannot copy that.

### 1.7 Arch AUR

- **[S]** Anyone can upload, and the AUR is not officially supported by Arch.
- **[S]** July 2025: three "-bin/patched" browser packages installed the Chaos RAT. Users spotted it via comments and VirusTotal, and the packages were removed within about two days.
  - https://linuxiac.com/malware-discovered-in-arch-linux-aur-packages/
- **Lesson:** Open upload with no review relies on users reading the build scripts.

### 1.8 Modrinth (Minecraft mods)

- **[S]** Content rules ban malware and undisclosed data upload. Moderators review new projects, and an in-house scanner flags code for technical review.
  - https://modrinth.com/legal/rules
- **[P]** "Windows Borderless" disclosure (2024-05-07):
  - The project was approved on 04-30 with a clean file.
  - Malicious versions followed on 05-02 to 05-06. They stole browser, Discord and Firefox credentials.
  - 319 downloads.
  - Found through a user report, then decompiled and removed.
  - Follow-ups: a shared known-malware hash API for launchers, an open-source scanner (modrinth/oracle), and research into sandboxing. Modrinth called Java sandboxing hard.
  - https://modrinth.com/news/article/windows-borderless-malware-disclosure

### 1.9 CurseForge (Overwolf)

- **[S]** Two-layer review:
  - Automated: integrity checks, ESET and ClamAV, blocking .exe/.sh/.bat, duplicate checks, keyword filters.
  - Then manual moderation, which can include in-game testing.
  - https://docs.curseforge.com/docs/capabilities/moderation/overview
  - https://blog.curseforge.com/our-mod-approval-process/
- **[P]** fractureiser incident report (2023-06-19):
  - The malware infected only mod JARs, and CurseForge said it evaded commercial antivirus software (paraphrase).
  - The attacker created accounts, and also compromised a creator's device to upload to popular projects.
  - Response: detection tools, a full-database rescan, new automated tests, and expert review with live testing.
  - Under consideration: mod signatures, wider 2FA, and clearer disclosure of what mods do.
  - The post also declares the app and website entirely safe again. That is the **anti-pattern** for wording.
  - https://blog.curseforge.com/safeguarding-our-community-curseforge-fighting-malware-incident-report/

### 1.10 fractureiser (community investigation)

- **[P]** Multi-stage Java malware:
  - Stage 0 was the infected mod, and later stages were downloaded.
  - It stole browser, Discord and Microsoft credentials and crypto wallets.
  - Stage 3 infected other JARs across the disk, including Gradle and Maven caches.
  - It hit CurseForge and BukkitDev, on Windows and Linux.
  - It was discovered on 2023-06-07 through an unauthorized Better Minecraft modpack update.
- **[P]** Proposals from the investigators:
  - Static analysis.
  - Mod signing with a key separate from the account, which needs a trust mechanism; Forge's earlier attempt saw little uptake.
  - Reproducible builds, noting that unpinned `-SNAPSHOT` Gradle plugins are a risk.
  - Sandboxing, since Java mods have full system access.
  - Distributing detectors through launchers.
  - https://hackmd.io/@jaskarth4/B1gaTOaU2
  - https://github.com/fractureiser-investigation/fractureiser/
- **Conflict:** The investigation page says the compromised accounts had 2FA enabled. CurseForge says a creator's device was compromised. Both can be true (a stolen session from the device), but neither source settles it: **UNRESOLVED**.
- **[S]** Modrinth scanned back about 10 months and found nothing, and CurseForge and Modrinth agreed to work on mod signing. Secondary sources only.
  - https://www.bitdefender.com/en-us/blog/hotforsecurity/fractureiser-malware-discovered-in-minecraft-mods-spreading-uncertainty
- **Lesson:** Stage 0 was a tiny downloader, so static scanning of the shipped JAR sees little. Runtime downloads escape install-time checks, which is exactly the `runtimeDownloads` disclosure nosblox already requires.

### 1.11 Thunderstore (Unity mods)

- **[S]** Global rules:
  - Malware is banned, including keyloggers, miners and token stealers, even when disclosed.
  - Obfuscation is discouraged.
  - Community moderators work a review queue of packages flagged by automatic systems.
  - Staff can delete packages.
  - https://wiki.thunderstore.io/moderation/global-rules
  - https://wiki.thunderstore.io/moderation/community-moderators
- Whether an automated malware scanner exists and what it does: **UNRESOLVED** (not documented in what I found).

### 1.12 Nexus Mods

- **[P]**
  - Uploads go through internal checks and VirusTotal; failing files are quarantined until a moderator reviews them.
  - Badges run from a green check to a red cross.
  - A red cross is not proof of malware, because harmless mods trip antivirus.
  - Users are told to also weigh download count, endorsements, file age and uploader history.
  - https://help.nexusmods.com/article/128-anti-virus-false-positives

### 1.13 npm and PyPI

- **[P]** PyPI in 2025:
  - Over 2,000 malware reports: 66% handled within 4 hours, 92% within 24 hours.
  - Over 50,000 projects use Trusted Publishing.
  - 17% of uploads carry attestations.
  - Typosquat detection, and checks for expired domains.
  - A July 2025 phishing campaign and a September 2025 GitHub Actions token-exfiltration campaign.
  - https://blog.pypi.org/posts/2025-12-31-pypi-2025-in-review
- **[S]** Project quarantine (from 2024):
  - A reversible hold: the project can't be installed and the owner can't modify it.
  - About 140 projects quarantined in the first months.
  - Reports from trusted reporters can trigger automatic quarantine (2026 telnyx incident).
  - https://blog.pypi.org/posts/2024-12-30-quarantine/
  - https://blog.pypi.org/posts/2026-04-02-incident-report-litellm-telnyx-supply-chain-attack/
- **[S]** PEP 740 attestations (Sigstore-backed, tied to the Trusted Publisher identity).
  - https://docs.pypi.org/attestations/
  - https://blog.trailofbits.com/2024/11/14/attestations-a-new-generation-of-signatures-on-pypi/
- **[S]** npm, September 2025:
  - chalk/debug and 16 other packages were compromised through a phished maintainer.
  - Then the self-replicating Shai-Hulud worm stole tokens through postinstall scripts.
  - Package counts conflict, from 187 to 500+: **UNRESOLVED**.
  - GitHub removed packages, blocked known indicators, and announced tighter tokens, trusted publishing and 2FA. The exact token rules are **UNRESOLVED** at the primary source.
  - https://aws.amazon.com/blogs/security/defending-against-supply-chain-attacks-like-chalk-debug-and-the-shai-hulud-worm
  - https://versprite.com/security-resources/npm-supply-chain-attack-shai-hulud-worm-compromises-500-packages
- **Lesson:** Big registries cannot prevent malware; they win on *time to takedown* plus a revocation path. A quarantine state (reversible, blocks install, keeps history) is a good model for a nosblox blocklist entry.

### 1.14 xz-utils (CVE-2024-3094)

- **[S]** A multi-year social-engineering campaign:
  - "Jia Tan" earned maintainer and release rights.
  - Pressure came from sock-puppet accounts.
  - The backdoor was in release tarballs, not in git.
  - Found on 2024-03-29 by Andres Freund through SSH timing.
  - https://www.techrepublic.com/article/xz-backdoor-linux/
  - https://www.infoq.com/news/2024/04/xz-backdoor/
- **Lesson:** Maintainer reputation can be gamed over years. Reproducing the *tarball* from *git* would have exposed the difference; reproducing a malicious tarball would not.
  - https://blog.josefsson.org/2025/04/17/verified-reproducible-tarballs/

---

## 2. Verification tools and signals

### 2.1 OpenSSF Scorecard

- **[P]** Twenty heuristic checks, including:
  - Maintained, Code-Review, Signed-Releases, Binary-Artifacts
  - Dangerous-Workflow, Pinned-Dependencies, Token-Permissions
  - Branch-Protection, Contributors, License, Security-Policy, Vulnerabilities
- **[P]** Caveats:
  - Signed-Releases "does not verify the signatures"; it only looks for files named `.sig`, `.asc`, `.sigstore`, `.intoto.jsonl` and similar.
  - Maintained looks at a 90-day window and says a low score can be fine for small utilities.
  - Several checks say a low score is not a definitive sign of risk.
  - https://github.com/ossf/scorecard/blob/main/docs/checks.md
- **Use:** Show it as a reputation input (Scorecard score and date), never as a verdict. **[I]** Running it locally likely needs a GitHub token (an API key), and that would need Emma's approval. The public scorecard.dev results API may avoid the token: **UNRESOLVED**.

### 2.2 SLSA and GitHub artifact attestations

- **[P]** SLSA v1.0 build levels:
  - L1: provenance exists but is easily forged.
  - L2: a hosted build platform signs the provenance, which stops tampering after the build.
  - L3: hardened builds, isolated runs and an inaccessible signing key, which stops tampering during the build.
  - Source integrity was removed from v1.0. The stated goal is that the artifact "was built as expected", not that it is benign.
  - https://slsa.dev/spec/v1.0/levels
- **[P]** GitHub artifact attestations:
  - Signed provenance recording the repo, workflow, commit SHA and trigger.
  - SLSA Build L2 alone, L3 through a reusable workflow.
  - The page says plainly that attestations don't show an artifact is secure; the consumer sets policy.
  - Verify with `gh attestation verify --repo owner/name`.
  - https://docs.github.com/en/actions/concepts/security/artifact-attestations
  - https://cli.github.com/manual/gh_attestation_verify
- **[I]** nosblox could verify these offline in Rust from a downloaded bundle (Sigstore bundle format) without the `gh` CLI. That needs a new dependency and an ADR. Feasibility and crate choice: **UNRESOLVED**.

### 2.3 Sigstore and cosign

- **[S]** Keyless signing:
  - Fulcio issues a short-lived certificate bound to an OIDC identity.
  - The event is logged in the Rekor transparency log.
  - The verifier must pin the expected identity and issuer.
  - https://docs.sigstore.dev/cosign/signing/overview/
- **[I]** A valid signature proves who signed and that the bytes are unchanged, not what the code does.

### 2.4 Reproducible builds

- **[P]** Definition: given the same source, build environment and instructions, anyone can recreate bit-for-bit identical artifacts. The claimant defines which artifacts and attributes are covered.
  - https://reproducible-builds.org/docs/definition/
- **[P/S]** Limits:
  - F-Droid's list of breakers (section 1.2).
  - xz shows reproducibility checks the build, not the input (section 1.14).
- **Native ports such as BO2Rust:** reproducing Rust or C++ builds across machines is real work (paths, timestamps, toolchains). A same-machine rebuild-and-hash is cheaper but proves less.

### 2.5 VirusTotal

- **[P]** The public API is for non-commercial or academic use only, rate-limited to 4 requests per minute. It must not be used in commercial products or services, and it may not substitute for antivirus products.
- **[S]** Violations risk a permanent ban for the person or organization (search summary only).
  - https://docs.virustotal.com/reference/getting-started
  - https://docs.virustotal.com/docs/difference-public-private
- **[P]** VirusTotal calls itself an aggregator. Submitted files are shared with partners, and *contents may be shared with premium customers*. Uploading a creator's unreleased file therefore leaks it.
  - https://docs.virustotal.com/docs/how-it-works
- **[S]** Verdicts are the vendors', and VirusTotal does not change them.
  - https://docs.virustotal.com/docs/false-positive
  - https://gtidocs.virustotal.com/docs/false-positive-contacts
- Full ToS clauses: **UNRESOLVED** (the page fetch returned no body).
- A clean scan means no engine flagged it at that time. Nothing I found says this in VirusTotal's own words: **[I]**. fractureiser evading commercial antivirus [P, CurseForge] is the evidence.
- **Use:** At most a manual, curator-side hash *lookup*, never an upload of someone else's file, never an automated product feature on the free API. That conflicts with the AGENTS.md "no antivirus scan" rule unless Emma changes scope.

### 2.6 Windows SmartScreen and Authenticode

- **[S]** EV certificates no longer bypass SmartScreen. Reputation builds per file hash, and new builds start with none.
  - https://learn.microsoft.com/windows/apps/package-and-deploy/smartscreen-reputation
  - https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options
- **[I]** Authenticode proves the publisher (by certificate) and integrity, not behavior. For mods and ports it is mostly absent (unsigned), so it is a weak signal here. Show "Signed by X (valid chain)" as a fact when present.

### 2.7 Signed commits and tags (maintainer signals)

- **[P]** GitHub's "Verified" badge means the signature checks against a key trusted for that signer (GPG, SSH or S/MIME). It says nothing about code safety, and it stays "Verified" even if the key is later revoked.
  - https://docs.github.com/en/authentication/managing-commit-signature-verification/about-commit-signature-verification
- **Other reputation signals:**
  - Commit activity, release cadence, contributor count and organizations (bus factor), repo age, issue responsiveness.
  - Scorecard Maintained and Contributors cover part of this [P].
  - xz shows all of these can be gamed [S].

### 2.8 Capability or static analysis (what nosblox's reports do)

- **[S]** Mandiant capa maps PE/ELF capabilities (imports, API patterns) to readable rules. Its own warning says packed or obfuscated samples defeat static analysis, and it suggests a sandbox run instead.
  - https://cloud.google.com/blog/topics/threat-intelligence/dynamic-capa-executable-behavior-cape-sandbox
  - https://pypi.org/project/flare-capa
- **[I]** Static reports are useful for disclosure ("imports WinHTTP / creates processes / writes outside the game folder"). They are evaded by:
  - packing
  - runtime downloads (fractureiser Stage 0)
  - reflection or JIT languages (Java, .NET, Lua)
  - Use them as an *anti-features* style disclosure, never as a clean/dirty verdict.

### 2.9 Runtime sandboxing feasibility

- **[S]** Windows AppContainer:
  - Microsoft treats AppContainer as a security boundary.
  - Unpackaged apps can run in one.
  - Win32 app isolation is still in preview.
  - LPAC (Less-Privileged AppContainer) needs Windows 10 1703+.
  - https://learn.microsoft.com/windows/win32/secauthz/app-isolation-packaging-with-vs
  - https://blogs.windows.com/windowsdeveloper/?p=56809
  - https://docs.rs/crate/rappct/latest/source/README.md
  - Running an arbitrary unpackaged game in it (GPU, audio, saves, install-folder writes, anti-cheat): **UNRESOLVED**. There is no official guidance.
- **[S]** Job Objects: Chromium uses them as *one layer* (one-process limit, UI limits) alongside restricted tokens, integrity levels and desktops.
  - https://chromium.googlesource.com/chromium/src/+/main/docs/design/sandbox.md
  - **[I]** On their own, Job Objects are lifetime and resource control, not containment. nosblox's current Job Object use should never be described as a sandbox.
- **[S]** macOS: App Sandbox entitlements are baked into the app's own signature, so they don't apply to a third-party binary without re-signing. `sandbox-exec` is deprecated but still works, with no supported replacement.
  - https://jmmv.dev/2019/11/macos-sandbox-exec.html
  - https://developer.apple.com/forums/thread/661939
- **[I]** Realistic stance:
  - Sandboxing SkyCraft (an SKSE DLL inside SkyrimSE.exe) is not feasible.
  - A BO2Rust-style native port *might* run under AppContainer or LPAC as an experiment, with network and file capabilities granted by the manifest.
  - That is a research spike, not a promise.
  - Modrinth itself calls Java sandboxing hard [P].

### 2.10 Revocation and blocklists, and a Nostr-signed curator list

- **Models in use:**
  - PyPI quarantine [S].
  - Modrinth's planned known-malware hash API for launchers [P].
  - Flathub's remove, revert and block [P].
  - winget and Homebrew removal with evidence [P].
- **[P]** NIP-51 lists:
  - Addressable "sets" are keyed by a `d` tag.
  - Relevant kinds: 30063 *release artifact sets* and 30267 *app curation sets*.
  - Kind 10000 is the mute list.
  - Private items can be NIP-44 encrypted.
  - https://github.com/nostr-protocol/nips/blob/master/51.md
- **[P]** NIP-32 labels: kind 1985 with `L` (namespace) and `l` (label) tags, targeting events, pubkeys or `r` (URL) tags. The spec names "distributed moderation" as a use. Label events are not replaceable; to change one, delete it via NIP-09 and republish.
  - https://github.com/nostr-protocol/nips/blob/master/32.md
- **[I]** Sketch:
  - A curator npub publishes a kind 30267 set, `d = nosblox-hub`, listing `a`/`r` refs to manifests by SHA-256.
  - A separate set or NIP-32 labels in namespace `io.nosblox.review` carry `reviewed`, `revoked:<reason>` and `capability:<x>`, each keyed by artifact hash.
- **[I]** Risks:
  - Replaceable events are latest-wins, so an attacker holding the curator key can rewrite the list.
  - Relays can withhold the newest version (freeze attack). Mitigate with several relays and a `created_at` monotonic check.
  - Key compromise needs an out-of-band rotation plan (NIP-46 signer, a pinned fallback key).
  - Revocation must only *add* blocks locally, never remove the local blocklist, and must never block uninstall or restore.

---

## 3. Proposed vetting pipeline

### Conflicts with current AGENTS.md (each needs Emma's scope change)

| Proposal | Conflicting AGENTS.md rule |
|---|---|
| A "hub" or catalog of listed mods | "Do not implement a catalog or publishing service" |
| Nostr-distributed curator list or blocklist | "No antivirus scan or online revocation"; relay traffic belongs to `nosblox-social` only, never manifests or deploy |
| Any antivirus or VirusTotal step | "No antivirus scan" |
| Curator "reviewed" labels shown as trust | Manifests reject "self-declared trust/safety claims"; "approvals are consent, never malware-free verdicts" |
| Provenance or attestation fetch at install | Deployment networking is limited to approved artifact acquisition |
| Listing many mods | Each artifact download is approval gate 1 (Emma states filename, URL, size) |

Tier (a) below fits today's rules except where marked. Tiers (b) and the Nostr list need scope approval.

### Tier (a): what nosblox can verify mechanically (facts, reproducible by anyone)

1. **Pin and hash match.** Exact filename, bytes, SHA-256 and official source URL with date (already in place). Never auto-follow updates; a new hash means new approval. This is the defence against Windows Borderless and fractureiser.
2. **Official-source check.** The download URL is on the project's own release host, with no redirector (the winget pattern). Today a human checks this when pinning.
3. **Provenance attestation, when present.** Verify a GitHub or Sigstore bundle against a pinned `repo` + `workflow` identity, and record the SLSA build level the attestation claims (L2, or L3 for a reusable workflow). *New dependency and ADR; fetching the bundle is new networking.*
4. **Source build reproducibility, for ports.** nosblox or the curator rebuilds from a pinned commit and compares hashes. Record "reproduced on <date>, <toolchain>" or "not reproducible". Compare the release tarball against the git tag (the xz lesson).
5. **Capability report** (TV1–TV5: built, fixture-tested on Windows only). Today it lists imports and network calls, plus the declared `runtimeDownloads`. Possible additions (not verified to exist): process creation, writes outside declared roots, packer detection. Shown as F-Droid-style anti-feature disclosures.
6. **Licence and notices present**, with an SPDX identifier, plus repository and commit provenance (exists).
7. **Signature facts.** Authenticode, a signed tag or GPG, shown as "signed by X" only.
8. **Local blocklist check** before install, replay and launch (exists).

### Tier (b): what curators and humans review

- **Who:** Emma as the only curator to start with, signing with her own npub. Later, optional extra curator npubs that a user chooses to follow. That is user consent, never a default trust grant.
- **What:**
  - Upstream identity (the official repo, not a fork).
  - Maintainer signals: Scorecard snapshot, repo age, release cadence, contributor count, signed tags.
  - Reading the install and build scripts and the diff since the last reviewed version.
  - Confirming the capability report matches the mod's stated purpose.
  - Checking licence compatibility.
  - Optional: a VirusTotal *hash lookup* only (never upload), recorded as a dated third-party observation. Conflicts with today's rules.
  - Watching upstream issue trackers, Modrinth/CurseForge disclosures and security news for revocations.
- **Output:** A signed, dated review record per artifact hash (who, when, which checks, what was seen). Revocation is a signed record with a reason, and it adds to the local blocklist.

### Tier (c): what nosblox must never claim

- Never "safe", "secure", "malware-free", "virus-free", "clean", "trusted", "certified", "guaranteed", "approved by nosblox" as a verdict, or "sandboxed" (unless a real AppContainer boundary exists for that run).
- Never imply that antivirus, Scorecard, a signature or reproducibility shows the code is benign.
- Never let a curator label override the user's own per-hash consent or the local blocklist.
- Never use CurseForge's "once again entirely safe" style of statement.

### Suggested honest badge wording (name the check, not the conclusion)

| Badge | Meaning shown on hover |
|---|---|
| **Hash pinned** | "This file's SHA-256 matches the one recorded from <source URL> on <date>." |
| **Official source** | "Downloaded from the project's own release page, not a mirror." |
| **Build provenance (SLSA L2/L3)** | "A signed attestation says this file was built by <workflow> in <repo> at commit <sha>. It says how it was built, not whether it's harmless." |
| **Rebuilt and matched** | "We rebuilt it from commit <sha> on <date> and got identical bytes." |
| **Capabilities: network · runs programs · downloads at run time** | Neutral disclosure, F-Droid anti-feature style. |
| **Reviewed by <curator name>, <date>** | "<curator> read the scripts and the capability report for this exact file. This is a person's opinion, not a guarantee." |
| **Revoked by <curator>: <reason>** | Blocks install and launch; uninstall still works. |
| **Not reviewed** | Default state. Shown plainly, not hidden. |

Model: Flathub "Verified" means identity only [P]; Nexus says a red cross is not proof of malware [P].

---

## 4. Cost and effort for a one-person project (all estimates are mine, not sourced)

| Tier item | One-time build | Ongoing per artifact | Realistic? |
|---|---|---|---|
| (a1–2, 6, 8) pins, official source, licence, blocklist | Already built | ~10–20 min per new version (human pinning) | Yes |
| (a5) capability report | Built, fixture-tested on Windows only (TV slice) | Seconds (automatic) | Yes; packer and process-creation flags would be new work |
| Gate cost (current rules) | — | Every new hub entry or version is a gate-1 download approval by Emma; port rebuilds touch gate 4 (toolchains) and the BO2Rust rules | This caps throughput more than engineering does |
| (a7) signature facts | ~1–3 days (Authenticode and tag parsing) | Automatic | Yes |
| (a3) attestation verification | ~1–2 weeks (Sigstore bundle verification in Rust, ADR, fixtures) | Automatic | Medium; only useful where upstreams publish attestations, few mods do today |
| (a4) reproducible rebuild for ports | ~1–3 weeks per toolchain to get deterministic | 30 min–hours per release | Only for the 1–3 ports nosblox owns; not for third-party mods |
| (b) human review | Review-record format plus Nostr signing: ~1 week | 30 min–2 h per new version, depending on the diff size | Caps the hub at tens of mods, not hundreds; review only what Emma would install herself |
| (b) monitoring for revocations | — | ~1 h/week | Yes, if the list stays small |
| Nostr curator list and revocation feed | ~1–2 weeks (kinds 30267/1985, multi-relay, freeze and rotation handling) | Low | Medium; needs a scope change first |
| Runtime sandbox (AppContainer) for ports | Research spike ~1–2 weeks; outcome uncertain | — | Experimental only; not feasible for SkyCraft or SKSE |
| VirusTotal | Free API is non-commercial only; uploading leaks files | — | At most a manual hash lookup; not a product feature |

**Realistic plan:**

1. Keep tier (a) items 1, 2, 5, 6 and 8 (done).
2. Add signature facts and the "Not reviewed / Reviewed by" wording.
3. Keep the hub small and hand-curated by Emma, keyed by exact hash.
4. Add attestation verification only when a listed upstream actually publishes attestations.
5. Treat sandboxing as research.

---

## 5. UNRESOLVED list

- Full VirusTotal ToS clauses (the fetch returned no body).
- The Homebrew unsigned-cask removal date and its outcome.
- Scoop Main bucket criteria.
- Current Debian keyring and NM details.
- Whether Thunderstore runs an automated malware scanner.
- fractureiser: whether the accounts had 2FA versus device compromise; whether Modrinth's back-scan and the CurseForge–Modrinth signing agreement happened (secondary sources only).
- npm Shai-Hulud package count (187 vs 500+) and the exact npm token-policy changes.
- Whether PyPI's automatic quarantine is current practice or partial (sources conflict).
- Whether an unpackaged game can run under AppContainer or LPAC with GPU, audio and saves.
- A Rust crate for offline Sigstore bundle verification.
- Whether the Scorecard public results API needs a token.
