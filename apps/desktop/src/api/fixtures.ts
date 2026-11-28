import type { Friend, Game, GameId, InviteLists, LauncherPackage, Settings, TipRecipient } from './types';
// REAL VALUES: only SkyCraft release metadata, its five Data-relative members,
// requirements and the static PC inventory are taken from docs/recon-m1.md.
// EXAMPLE DATA: every other package, ownership attestation, all trust labels,
// dates, play history, repository slugs (except recon-backed SkyCraft), friends,
// invites, npubs, tip splits/providers/results and generated example codes.
// No example identifier, hash, URL, payment or trust label represents real evidence.
/** Full requirement names and short badges, including games absent from inventory. */
export const gameLookup: Record<GameId, { name: string; badge: string }> = {
    skyrim: { name: 'Skyrim Special Edition', badge: 'SK' },
    minecraft: { name: 'Minecraft', badge: 'MC' },
    fallout4: { name: 'Fallout 4', badge: 'F4' },
    outerwilds: { name: 'Outer Wilds', badge: 'OW' },
    gtasa: { name: 'GTA San Andreas', badge: 'SA' },
    skate3: { name: 'Skate 3', badge: 'S3' },
    hl2: { name: 'Half-Life 2', badge: 'HL2' },
    bo2: { name: 'Black Ops II', badge: 'BO2' },
    ror2: { name: 'Risk of Rain 2', badge: 'RoR2' },
    dide: { name: 'Dead Island DE', badge: 'DI' },
};
export const skycraftFiles = [
    'Data/SKSE/Plugins/SkyCraft.dll', 'Data/SKSE/Plugins/SkyCraft.ini',
    'Data/SKSE/Plugins/SkyCraft/SkyCraft-Minecraft.zip',
    'Data/SKSE/Plugins/SkyCraft/LICENSE.txt', 'Data/SKSE/Plugins/SkyCraft/THIRD-PARTY-NOTICES.md',
];
export const catalogFixtures: LauncherPackage[] = [
    {
        id: 'skycraft', title: 'SkyCraft', kind: 'passthrough', author: 'chasmlol', displayTitle: 'SkyCraft', repo: 'SkyCraft', maturity: null, featured: true, addedAt: '2026-10-01T12:00:00Z', lastPlayedAt: null, trustApprovalPending: false, version: '0.1.2', licence: 'MIT',
        sha256: '1133ecde384d70d5261cbc9ba149bc7b544e1653b78846a1623b56241bb392c3',
        description: 'Play Skyrim as a Minecraft player. Skyrim draws the world while a hidden Minecraft runs your movement, blocks and combat.',
        games: ['skyrim', 'minecraft'], ownedGameIds: ['skyrim', 'minecraft'], missingGameIds: [], readiness: 'You own both', ready: false, gamePresent: true,
        multiplayer: true, trust: 'Scanned', example: false, isLocal: false, state: 'fresh', runtimeDownloads: true,
        components: [
            {
                id: 'skse', title: 'SKSE 2.3.1 for 1.7.104', name: 'SKSE', instructions: 'Download the Steam 2.3.1 file from Nexus Mods, then choose the file. nosblox checks it before use.', verified: false,
                guide: { fileLabel: 'Skyrim Script Extender (SKSE64) Steam', section: 'Main files', steps: ['Sign in to Nexus Mods if it asks. A free account works.', 'Click Manual download, then Slow download if it offers a choice.', 'Keep this window open. nosblox finds the file when the download finishes.'], avoid: ['Not the GOG version', 'Not an older version such as 2.2.6'] },
            },
            {
                id: 'address-library', title: 'Address Library v13', name: 'Address Library', instructions: 'The “All in One (1.7.104.0)” file from Nexus Mods.', verified: false,
                guide: { fileLabel: 'Address Library All in One (1.7.104.0)', section: 'Main files', steps: ['Sign in to Nexus Mods if it asks. A free account works.', 'Click Manual download, then Slow download if it offers a choice.', 'Keep this window open. nosblox finds the file when the download finishes.'], avoid: ['Not Offsets lookup files', 'Not the Special Edition (1.5.97) file', 'Not the older 1.7.99 file'] },
            },
        ],
        tipRecipientCount: 2,
        runtimeDownloadDescription: 'Bundled Prism downloads Minecraft, Fabric and Java on first run.',
        // EXAMPLE DATA: outcomes in the shape the CLI sends (verification-and-tips.md 2.4), measured from nothing.
        evidence: { level: 'unverified', checks: [
            { id: 'hash-pin', outcome: 'matches' }, { id: 'local-approval', outcome: 'missing' }, { id: 'blocklist', outcome: 'not-listed' },
            { id: 'capability-report', outcome: 'ran' }, { id: 'built-from-pinned-source', outcome: 'not-applicable' },
            { id: 'antivirus', outcome: 'not-run' }, { id: 'dependency-scan', outcome: 'not-run' }, { id: 'reproducible-build', outcome: 'not-run' },
            { id: 'curator-attestation', outcome: 'none' },
        ] },
    },
    ...[
        ['bo2rust', 'Black Ops II', 'port', 'bo2', '', 'You', 'You own Black Ops II', 'Unverified'],
        ['hl2rs', 'Half-Life 2', 'port', 'hl2', '', 'kvalls', 'You own Half-Life 2', 'Source-matched'],
        ['ror2l', 'Risk of Rain 2', 'port', 'ror2', '', 'You', 'You own Risk of Rain 2', 'Reviewed'],
        ['falloutcraft', 'FalloutCraft', 'passthrough', 'fallout4', 'minecraft', 'zeyvu', 'Needs Fallout 4', 'Unverified'],
        ['owcraft', 'OWCraft', 'passthrough', 'outerwilds', 'minecraft', 'Yaekai', 'Needs Outer Wilds', 'Blocked'],
        ['dide', 'Dead Island DE', 'port', 'dide', '', 'You', 'You own Dead Island DE', 'Scanned'],
        ['skateas', 'GTA San AnSkateas', 'passthrough', 'gtasa', 'skate3', 'ryglizzy', 'Needs GTA San Andreas', 'Unverified'],
    ].map(([id, title, kind, game, companion, author, readiness, trust]) => ({
        id: id!, title: title!, kind: kind as LauncherPackage['kind'], author: author!, version: 'prototype',
        licence: 'Not provided', sha256: null, description: kind === 'port' ? 'A native runtime using your own installed game content. This build is unfinished.' : 'Two game worlds, one new way to play. ',
        games: (companion ? [game!, companion] : [game!]) as GameId[],
        ownedGameIds: (kind === 'port' ? [game!] : companion === 'minecraft' ? ['minecraft'] : []) as GameId[],
        missingGameIds: (kind === 'port' ? [] : companion === 'minecraft' ? [game!] : [game!, companion!]) as GameId[],
        displayTitle: kind === 'port' ? `${gameLookup[game as GameId].name} · Rust port` : title!,
        // Preserve repository-like titles; other repos use existing ids as example slugs.
        repo: id === 'hl2rs' ? 'hl2-rs' : id!,
        maturity: kind === 'port' ? (id === 'hl2rs' ? 'Partial campaign' as const : 'Prototype' as const) : null,
        featured: false, addedAt: `2026-09-${String(10 + ['bo2rust', 'hl2rs', 'ror2l', 'falloutcraft', 'owcraft', 'dide', 'skateas'].indexOf(id!)).padStart(2, '0')}T12:00:00Z`,
        lastPlayedAt: ['hl2rs', 'ror2l'].includes(id!) ? '2026-10-05T18:00:00Z' : null,
        trustApprovalPending: trust === 'Unverified',
        readiness: readiness!, ready: kind === 'port', gamePresent: kind === 'port',
        multiplayer: id === 'bo2rust', trust: trust as LauncherPackage['trust'], example: true,
        isLocal: ['bo2rust', 'ror2l', 'dide'].includes(id!), state: ['hl2rs', 'ror2l'].includes(id!) ? 'installed' as const : 'fresh' as const, components: [], runtimeDownloads: false,
        tipRecipientCount: 1,
        ...(kind === 'port' ? { port: {
                ownedContent: 'Game content found.', build: 'Source build ready · unfinished prototype',
                host: id === 'bo2rust' ? 't6-session server → ready JSON → launch configuration' : 'Single-player',
                join: id === 'bo2rust' ? 't6-client reads the generated launch configuration · loopback only' : 'Single-player',
                saveLocation: '%LOCALAPPDATA%\\nosblox\\ports\\' + id + '\\saves\\example-build',
            } } : {}),
    })),
];
/** EXAMPLE DATA: tip recipients per package for mock mode. Real recipients reach the window only when a tip is opened. */
const skycraftRecipients: TipRecipient[] = [
    { name: 'chasmlol', npub: 'npub1examplechasmlol', providerDomain: 'author.example.invalid', weight: 80, role: 'author' },
    { name: 'SKSE team', npub: 'npub1exampleskseteam', providerDomain: 'component.example.invalid', weight: 20, role: 'component' },
];
const portRecipients: TipRecipient[] = [{ name: 'Port contributor', npub: 'npub1examplecontributor', providerDomain: 'tips.example.invalid', weight: 100, role: 'port author' }];
export const tipRecipientFixtures = (packageId: string): TipRecipient[] => packageId === 'skycraft' ? skycraftRecipients : portRecipients;
/**
 * EXAMPLE DATA: capability reports for the SkyCraft files, in the shape `plan --json` sends
 * (verification-and-tips.md 2.1, 2.3). Hashes, counts and names are made up; nothing was read.
 */
export const exampleReportFiles = [
    { name: 'Data/SKSE/Plugins/SkyCraft.dll', sha256: '5c'.repeat(32) },
    { name: 'Data/SKSE/Plugins/SkyCraft/SkyCraft-Minecraft.zip', sha256: '7d'.repeat(32) },
];
export const exampleReports: Record<string, unknown> = {
    ['5c'.repeat(32)]: { schema_version: 1, analyzer: 1, sha256: '5c'.repeat(32), size: 4036608, format: 'pe', analysis: 'full', reason: null,
        pe: { machine: 'x64', kind: 'dll', imported_dlls: 12, imported_functions: 310 },
        capabilities: [{ id: 'network', count: 2, evidence: ['winhttp.dll!WinHttpOpen', 'ws2_32.dll!connect'] }, { id: 'process-start', count: 1, evidence: ['kernel32.dll!CreateProcessW'] }],
        notes: ['loads-libraries-at-runtime'], members: null },
    ['7d'.repeat(32)]: { schema_version: 1, analyzer: 1, sha256: '7d'.repeat(32), size: 21074432, format: 'zip', analysis: 'partial', reason: 'bounds', pe: null,
        capabilities: [{ id: 'dynamic-code', count: 3, evidence: ['mods/example.jar > com/example/Loader.class > java/net/URLClassLoader'] }, { id: 'native-library', count: 1, evidence: ['mods/example.jar > com/example/Native.class > java/lang/System.loadLibrary'] }, { id: 'network', count: 14, evidence: ['Prism/example.dll > ws2_32.dll!connect'] }],
        notes: ['members-skipped', 'uses-reflection'], members: { total: 3630, analysed: 3628, pe: 37, class: 2556, archives: 52, skipped: 2, truncated: false } },
};
export const exampleDiffs: Record<string, unknown> = {
    ['5c'.repeat(32)]: { baseline_sha256: '4b'.repeat(32), reason: null, added: ['process-start'], removed: [], notes_added: [], notes_removed: [] },
    ['7d'.repeat(32)]: { baseline_sha256: null, reason: 'no-baseline', added: [], removed: [], notes_added: [], notes_removed: [] },
};
export const gameFixtures: Game[] = [
    { id: 'skyrim', title: 'Skyrim Special Edition', version: '1.7.104.0', source: 'Steam', policy: 'allowed', note: 'Executable version' },
    { id: 'minecraft', title: 'Minecraft', version: 'account', source: 'Microsoft Store', policy: 'allowed', note: 'Registered Store placeholder. Sign in with your Microsoft account.' },
    ...[['bo2', 'Black Ops II'], ['hl2', 'Half-Life 2'], ['ror2', 'Risk of Rain 2'], ['dide', 'Dead Island DE']].map(([id, title]) => ({ id: id!, title: title!, version: 'not measured', source: 'Steam', policy: 'allowed' as const, note: '' })),
    ...['Rainbow Six Siege', 'Deadlock', 'HELLDIVERS 2'].map(title => ({ id: title, title, version: 'not measured', source: 'Steam', policy: 'mods-off' as const, note: 'Online / anti-cheat policy · Mods off' })),
];
export const friendFixtures: Friend[] = [
    { id: 'a'.repeat(64), name: 'Alex', npub: 'npub1examplealex', presence: 'playing', activity: 'Playing SkyCraft', packageId: 'skycraft' },
    { id: 'b'.repeat(64), name: 'Casey', npub: 'npub1examplecasey', presence: 'playing', activity: 'Playing FalloutCraft', packageId: 'falloutcraft' },
    { id: 'c'.repeat(64), name: 'Sam', npub: 'npub1examplesam', presence: 'online', activity: 'In nosblox' },
    { id: 'd'.repeat(64), name: 'Riley', npub: 'npub1exampleriley', presence: 'offline', activity: 'Last seen yesterday' },
];
/** Synthetic consent states only. No received invite is accepted automatically. */
export function inviteFixtures(now: number): InviteLists {
    const common = { packageId: 'skycraft', packageVersion: '0.1.2', packageSha256: catalogFixtures[0]!.sha256, expiresAt: now + 86400 };
    return {
        hosted: [
            { ...common, inviteId: '1'.repeat(32), invitee: friendFixtures[0]!.id, inviteeNpub: friendFixtures[0]!.npub, createdAt: now, state: 'invited' },
            { ...common, inviteId: '2'.repeat(32), invitee: friendFixtures[0]!.id, inviteeNpub: friendFixtures[0]!.npub, createdAt: now, state: 'accepted' },
        ],
        received: [{ ...common, inviteId: '3'.repeat(32), host: friendFixtures[0]!.id, hostNpub: friendFixtures[0]!.npub, note: null, state: { state: 'pending' }, compat: null }],
    };
}
/** EXAMPLE DATA: a BO2Rust lobby a friend hosts (slice 2). The address and ids are made up; the code never reaches this window. */
export function portInviteFixtures(now: number): InviteLists {
    const common = { packageId: 'bo2rust', packageVersion: '0.1.0', packageSha256: null, expiresAt: now + 86400 };
    const descriptor = { sessionId: '5'.repeat(32), packageId: 'bo2rust', packageVersion: '0.1.0', join: { kind: 'port-lobby' as const, host: '192.168.1.20', port: 52144 } };
    return {
        hosted: [{ ...common, inviteId: '6'.repeat(32), invitee: friendFixtures[0]!.id, inviteeNpub: friendFixtures[0]!.npub, createdAt: now, state: 'accepted' }],
        received: [{ ...common, inviteId: '4'.repeat(32), host: friendFixtures[0]!.id, hostNpub: friendFixtures[0]!.npub, note: null,
            state: { state: 'joinable', descriptor, sessionExpiresAt: now + 43200 }, compat: null }],
    };
}
export const defaultSettings: Settings = {
    enabled: { qr: true, phone: true, nwc: true, handoff: true }, defaultMethod: 'qr', rules: [],
    nwcConnected: true, perZapCap: 5000, perDayCap: 10000, allowance: false,
    identity: 'remote', friendsVisibility: 'private', trustPolicy: 'approve-version',
    relays: ['relay-one.example.invalid', 'relay-two.example.invalid', 'relay-three.example.invalid'],
};
/**
 * EXAMPLE DATA (HX14): `nosblox updates --json` as the CLI prints it, one row per status. Versions,
 * hashes, dates and reasons are made up; only the shape and the step commands follow hub.rs.
 */
export function updatesFixture(): unknown {
    const step = (order: number, command: string, args: string[], what: string) => ({ order, command, args, what });
    const row = (entry: string, title: string | null, status: string, message: string, extra: Record<string, unknown> = {}) => ({
        entry, title, installed: { source: 'deployment-ledger', version: null, source_rev: null, sha256: [], ledger_state: 'deployed', pin_state: 'listed', other_builds: [] },
        status, message, interrupted: false, current_pin: null, changed_artifacts: [], pending_updates: [], revocation: null, steps: [], ...extra,
    });
    return {
        schema: 'nosblox-updates/v1',
        network: 'none: nosblox never asks an upstream for releases; curators record them in the catalog',
        catalog: true,
        items: [
            row('skycraft', 'SkyCraft', 'update-available', 'Version 0.1.2 is listed; 0.1.1 is installed. Updating removes 0.1.1 (exact restore) and installs 0.1.2 after you agree; new files need your approval.', {
                installed: { source: 'deployment-ledger', version: '0.1.1', source_rev: null, sha256: ['1a'.repeat(32)], ledger_state: 'deployed', pin_state: 'listed', other_builds: [] },
                current_pin: { version: '0.1.2', source_rev: null },
                changed_artifacts: [{ id: 'skycraft', sha256: '2b'.repeat(32), previous_sha256: '1a'.repeat(32) }],
                steps: [
                    step(1, 'uninstall', ['skycraft', '--json'], 'Remove the installed pin; the game folder is restored exactly.'),
                    step(2, 'plan', ['skycraft', '--json'], 'Plan the new pin. The plan\'s digest and its new hashes make the one consent screen.'),
                    step(3, 'install', ['skycraft', '--expect-plan', '<digest from step 2>', '--json'], 'Install the new pin after the player agrees; each new hash needs new approval (--approve-download, --approve-native).'),
                ],
            }),
            row('bo2rust', 'BO2Rust', 'up-to-date', 'd60deaa7 is the listed pin.', {
                installed: { source: 'port-runtime', version: null, source_rev: 'd60deaa7', sha256: ['3c'.repeat(32)], ledger_state: null, pin_state: 'listed', other_builds: [] },
                current_pin: { version: '0.4.0', source_rev: 'd60deaa7' },
            }),
            row('openttd', 'OpenTTD', 'update-pending-review', 'A newer upstream release (15.1) exists and has not been reviewed. nosblox does not offer it until it is reviewed and pinned; 15.0 stays as it is.', {
                installed: { source: 'pinned-release', version: '15.0', source_rev: null, sha256: ['4d'.repeat(32)], ledger_state: null, pin_state: 'listed', other_builds: [] },
                current_pin: { version: '15.0', source_rev: null },
                pending_updates: [{ version: '15.1', noted_on: '2026-11-20', noted_by: 'Example curator', upstream_url: null, note: null }],
            }),
            row('openrct2', 'OpenRCT2', 'installed-pin-revoked', 'The set-up release 0.4.20 is revoked: Example reason: the archive was replaced upstream. Set-up and Play are blocked; removing it still works.', {
                installed: { source: 'pinned-release', version: '0.4.20', source_rev: null, sha256: ['5e'.repeat(32)], ledger_state: null, pin_state: 'revoked', other_builds: [] },
                current_pin: { version: '0.4.21', source_rev: null },
                revocation: { sha256: null, reason: 'Example reason: the archive was replaced upstream.', on: '2026-11-21', by: 'Example curator' },
                steps: [step(1, 'release', ['remove', 'openrct2', '--json'], 'Remove the revoked release\'s folder; the player\'s own files and saves written elsewhere stay.')],
            }),
            row('example-old-mod', null, 'installed-pin-unknown', 'example-old-mod is not in the nosblox catalog.'),
            row('openmw', 'OpenMW', 'update-available', 'Version 0.49.0 is listed; 0.48.0 is set up. Updating obtains and unpacks 0.49.0 beside it after you agree; its new files need your approval. Nothing of 0.48.0 is deleted.', {
                installed: { source: 'pinned-release', version: '0.48.0', source_rev: null, sha256: ['6a'.repeat(32)], ledger_state: null, pin_state: 'listed', other_builds: [] },
                current_pin: { version: '0.49.0', source_rev: null },
                changed_artifacts: [{ id: 'windows-x64', sha256: '8b'.repeat(32), previous_sha256: '6a'.repeat(32) }],
                steps: [
                    step(1, 'release', ['setup', 'openmw', '--json'], 'Obtain and unpack the listed pin after the player agrees; a file that must be downloaded needs --approve-download.'),
                    step(2, 'release', ['plan', 'openmw', '--json'], 'Show the files to approve. The plan\'s digest and its new hashes make the one consent screen.'),
                    step(3, 'release', ['approve', 'openmw', '--expect-plan', '<digest from step 2>', '--json'], 'Approve the new files after the player agrees; each new hash needs new approval.'),
                ],
            }),
        ],
    };
}
