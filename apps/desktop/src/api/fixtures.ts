import type { Friend, Game, Invite, LauncherPackage, Settings } from './types';
// REAL VALUES: only SkyCraft release metadata, its five Data-relative members,
// requirements and the static PC inventory are taken from docs/recon-m1.md.
// EXAMPLE DATA: every other package, ownership attestation, all trust labels,
// friends, invites, npubs, tip splits/providers/results and generated example codes.
// No example identifier, hash, URL, payment or trust label represents real evidence.
export const skycraftFiles = [
    'Data/SKSE/Plugins/SkyCraft.dll', 'Data/SKSE/Plugins/SkyCraft.ini',
    'Data/SKSE/Plugins/SkyCraft/SkyCraft-Minecraft.zip',
    'Data/SKSE/Plugins/SkyCraft/LICENSE.txt', 'Data/SKSE/Plugins/SkyCraft/THIRD-PARTY-NOTICES.md',
];
export const catalogFixtures: LauncherPackage[] = [
    {
        id: 'skycraft', title: 'SkyCraft', kind: 'passthrough', creator: 'chasmlol', version: '0.1.2', licence: 'MIT',
        sha256: '1133ecde384d70d5261cbc9ba149bc7b544e1653b78846a1623b56241bb392c3',
        description: 'Play Skyrim as a Minecraft player. Skyrim draws the world while a hidden Minecraft runs your movement, blocks and combat.',
        games: ['skyrim', 'minecraft'], readiness: 'You own both · 2 quick steps', ready: false, gamePresent: true,
        multiplayer: true, trust: 'Scanned', example: false, local: false, state: 'fresh', runtimeDownloads: true,
        components: [
            { id: 'skse', title: 'SKSE 2.3.1 for 1.7.104', instructions: 'Download the Steam 2.3.1 file from Nexus Mods, then choose the file. nosblox checks it before use.', verified: false },
            { id: 'address-library', title: 'Address Library v13', instructions: 'The “All in One (1.7.104.0)” file from Nexus Mods.', verified: false },
        ],
        recipients: [
            { name: 'chasmlol', npub: 'npub1examplechasmlol', providerDomain: 'author.example.invalid', weight: 80, role: 'author' },
            { name: 'SKSE team', npub: 'npub1exampleskseteam', providerDomain: 'component.example.invalid', weight: 20, role: 'component' },
        ],
    },
    ...[
        ['bo2rust', 'BO2 Rust', 'port', 'bo2', '', 'Only on this PC', 'You own Black Ops II · prototype', 'Unverified'],
        ['hl2rs', 'hl2-rs', 'port', 'hl2', '', 'kvalls', 'You own Half-Life 2 · partial campaign', 'Source-matched'],
        ['ror2l', 'ror2l', 'port', 'ror2', '', 'Only on this PC', 'You own Risk of Rain 2 · prototype', 'Reviewed'],
        ['falloutcraft', 'FalloutCraft', 'passthrough', 'fallout4', 'minecraft', 'zeyvu', 'Needs Fallout 4', 'Unverified'],
        ['owcraft', 'OWCraft', 'passthrough', 'outerwilds', 'minecraft', 'Yaekai', 'Needs Outer Wilds', 'Blocked'],
        ['dide', 'DIDE Rust', 'port', 'dide', '', 'Only on this PC', 'You own Dead Island DE · prototype', 'Scanned'],
        ['skateas', 'GTA San AnSkateas', 'passthrough', 'gtasa', 'skate3', 'ryglizzy', 'Needs GTA San Andreas 1.0 US', 'Unverified'],
    ].map(([id, title, kind, game, companion, creator, readiness, trust]) => ({
        id: id!, title: title!, kind: kind as LauncherPackage['kind'], creator: creator!, version: 'prototype',
        licence: 'Not provided', sha256: null, description: kind === 'port' ? 'A native runtime using your own installed game content. This build is unfinished.' : 'Two game worlds, one new way to play. ',
        games: companion ? [game!, companion] : [game!], readiness: readiness!, ready: kind === 'port', gamePresent: kind === 'port',
        multiplayer: id === 'bo2rust', trust: trust as LauncherPackage['trust'], example: true,
        local: creator === 'Only on this PC', state: 'fresh' as const, components: [], runtimeDownloads: false,
        recipients: [{ name: 'Port contributor', npub: 'npub1examplecontributor', providerDomain: 'tips.example.invalid', weight: 100, role: 'port author' }],
        ...(kind === 'port' ? { port: {
                ownedContent: 'Game content found.', build: 'Source build ready · unfinished prototype',
                host: id === 'bo2rust' ? 't6-session server → ready JSON → launch configuration' : 'Single-player',
                join: id === 'bo2rust' ? 't6-client reads the generated launch configuration · loopback only' : 'Single-player',
                saveLocation: '%LOCALAPPDATA%\\nosblox\\ports\\' + id + '\\saves\\example-build',
            } } : {}),
    })),
];
export const gameFixtures: Game[] = [
    { id: 'skyrim', title: 'Skyrim Special Edition', version: '1.7.104.0', source: 'Steam', policy: 'allowed', note: 'Executable version' },
    { id: 'minecraft', title: 'Minecraft', version: 'account', source: 'Microsoft Store', policy: 'allowed', note: 'Registered Store placeholder. Sign in with your Microsoft account.' },
    ...[['bo2', 'Black Ops II'], ['hl2', 'Half-Life 2'], ['ror2', 'Risk of Rain 2'], ['dide', 'Dead Island DE']].map(([id, title]) => ({ id: id!, title: title!, version: 'not measured', source: 'Steam', policy: 'allowed' as const, note: '' })),
    ...['Rainbow Six Siege', 'Deadlock', 'HELLDIVERS 2'].map(title => ({ id: title, title, version: 'not measured', source: 'Steam', policy: 'mods-off' as const, note: 'Online / anti-cheat policy · Mods off' })),
];
export const friendFixtures: Friend[] = [
    { id: 'alex', name: 'Alex', npub: 'npub1examplealex', presence: 'playing', activity: 'Playing SkyCraft', packageId: 'skycraft' },
    { id: 'sam', name: 'Sam', npub: 'npub1examplesam', presence: 'online', activity: 'In nosblox' },
    { id: 'riley', name: 'Riley', npub: 'npub1exampleriley', presence: 'offline', activity: 'Last seen yesterday' },
];
export const inviteFixtures: Invite[] = [{ id: 'incoming', friend: { id: 'jordan', name: 'Jordan', npub: 'npub1examplejordan', presence: 'online', activity: 'In nosblox' }, packageId: 'skycraft', packageTitle: 'SkyCraft' }];
export const defaultSettings: Settings = {
    enabled: { qr: true, phone: true, nwc: true, handoff: true }, defaultMethod: 'qr', rules: [],
    nwcConnected: true, perZapCap: 5000, perDayCap: 10000, allowance: false,
    identity: 'remote', friendsVisibility: 'private', trustPolicy: 'approve-version',
    relays: ['relay-one.example.invalid', 'relay-two.example.invalid', 'relay-three.example.invalid'],
};
