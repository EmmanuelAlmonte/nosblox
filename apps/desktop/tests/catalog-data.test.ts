import { describe, expect, it } from 'vitest';
import { catalogFixtures, gameLookup } from '../src/api/fixtures';
import { MockApi } from '../src/api/mock';
import { joinability, missingGameMessage, primaryAction } from '../src/api/policy';
import { TauriApi } from '../src/api/tauri';
import type { DeploymentState, Scenario } from '../src/api/types';

describe('catalog data for UI review', () => {
    it('has readable titles, real author fields, separate maturity and example dates', () => {
        for (const pkg of catalogFixtures) {
            expect(pkg.displayTitle.length).toBeGreaterThan(0);
            expect(pkg.author.length).toBeGreaterThan(0);
            expect(pkg.author).not.toBe('Only on this PC');
            expect(pkg).not.toHaveProperty('creator');
            expect(pkg).not.toHaveProperty('local');
            expect(pkg.readiness).not.toMatch(/prototype|partial campaign|steps|files still needed/i);
            expect(Number.isNaN(Date.parse(pkg.addedAt))).toBe(false);
            if (pkg.lastPlayedAt) expect(Number.isNaN(Date.parse(pkg.lastPlayedAt))).toBe(false);
            expect(pkg.maturity).toBe(pkg.kind === 'port' ? pkg.id === 'hl2rs' ? 'Partial campaign' : 'Prototype' : null);
            expect(pkg.title).not.toMatch(/hl2-rs|ror2l|DIDE Rust/);
            expect(pkg.displayTitle).toBe(pkg.kind === 'port' ? `${gameLookup[pkg.games[0]!].name} · Rust port` : pkg.title);
        }
        expect(catalogFixtures.filter(pkg => pkg.featured).map(pkg => pkg.id)).toEqual(['skycraft']);
        expect(catalogFixtures.find(pkg => pkg.id === 'skycraft')?.repo).toBe('SkyCraft');
        expect(catalogFixtures.find(pkg => pkg.id === 'hl2rs')?.repo).toBe('hl2-rs');
        expect(catalogFixtures.find(pkg => pkg.id === 'ror2l')?.repo).toBe('ror2l');
    });
    it('covers all required games with full names and badges and coherent availability', () => {
        for (const pkg of catalogFixtures) {
            for (const id of pkg.games) {
                expect(gameLookup[id]).toMatchObject({ name: expect.any(String), badge: expect.any(String) });
                expect([...pkg.ownedGameIds, ...pkg.missingGameIds]).toContain(id);
            }
            expect(pkg.gamePresent).toBe(pkg.missingGameIds.length === 0);
            expect(pkg.ownedGameIds.some(id => pkg.missingGameIds.includes(id))).toBe(false);
        }
    });
    it.each([
        ['skycraft', 'setup'], ['bo2rust', 'setup'], ['hl2rs', 'play'], ['ror2l', 'play'],
        ['falloutcraft', 'get-game'], ['skateas', 'get-game'], ['owcraft', 'blocked'], ['dide', 'setup'],
    ] as const)('fresh %s offers %s', async (id, kind) => {
        const pkg = await new MockApi(0).getPackage(id);
        const action = primaryAction(pkg);
        expect(action.kind).toBe(kind);
        if (action.kind === 'setup') expect(action.steps).toContain('Review and confirm the install');
        if (action.kind === 'get-game') expect(action.gameName).toBe(gameLookup[pkg.missingGameIds[0]!].name);
        if (action.kind === 'blocked') expect(action.reason.length).toBeGreaterThan(0);
    });
    it('lists manual prerequisites and per-release approval separately', async () => {
        const api = new MockApi(0);
        expect(primaryAction(await api.getPackage('skycraft'))).toEqual({ kind: 'setup', steps: ['Add SKSE 2.3.1 from Nexus Mods', 'Add Address Library v13', 'Review and confirm the install'] });
        const action = primaryAction(await api.getPackage('bo2rust'));
        expect(action).toEqual({ kind: 'setup', steps: ['Approve this release for this version', 'Review and confirm the install'] });
        await api.importManualFile('skse', 'C:\\Downloads\\fixture.7z');
        expect(primaryAction(await api.getPackage('skycraft'))).toEqual({ kind: 'setup', steps: ['Add Address Library v13', 'Review and confirm the install'] });
    });
    it.each([
        ['fresh', 'setup'], ['manual-needed', 'setup'], ['installed', 'play'], ['playing', 'playing'],
        ['drift', 'blocked'], ['game-missing', 'get-game'], ['install-failed', 'setup'],
        ['game-running', 'playing'], ['recovered', 'play'],
    ] as const)('SkyCraft %s offers %s', async (scenario: Scenario, kind) => {
        const api = new MockApi(0);
        api.setScenario(scenario, 'normal');
        const pkg = await api.getPackage('skycraft');
        const action = primaryAction(pkg);
        expect(action.kind).toBe(kind);
        if (scenario === 'game-missing') {
            expect(action).toEqual({ kind: 'get-game', gameId: 'skyrim', gameName: 'Skyrim Special Edition' });
            expect(missingGameMessage(pkg)).toBe('Install Skyrim Special Edition, then check again.');
        }
    });
    it('never offers Play with missing prerequisites, consent, trust, or a busy transaction', async () => {
        const pkg = await new MockApi(0).getPackage('hl2rs');
        expect(primaryAction({ ...pkg, components: [{ id: 'test', title: 'Test component', instructions: '', verified: false }] }).kind).toBe('setup');
        expect(primaryAction({ ...pkg, trustApprovalPending: true }).kind).toBe('setup');
        expect(primaryAction({ ...pkg, trust: 'Blocked' }).kind).toBe('blocked');
        expect(primaryAction({ ...pkg, gamePresent: false }).kind).toBe('get-game');
        for (const state of ['checking', 'backing-up', 'installing', 'verifying', 'rolling-back', 'restoring'] as DeploymentState[])
            expect(primaryAction({ ...pkg, state }).kind).toBe('blocked');
        expect(primaryAction({ ...pkg, state: 'starting' }).kind).toBe('playing');
    });
    it.each(['hl2rs', 'ror2l'])('launches installed grid port %s and prevents a duplicate launch', async id => {
        const api = new MockApi(0);
        const states = [];
        for await (const step of api.launch(id)) states.push(step.state);
        expect(states).toEqual(['starting', 'playing']);
        expect(primaryAction(await api.getPackage(id))).toEqual({ kind: 'playing' });
        await expect(api.launch(id)[Symbol.asyncIterator]().next()).rejects.toThrow('not ready to launch');
    });
    it('confirmed mock install clears pending consent and becomes playable', async () => {
        const api = new MockApi(0);
        for await (const step of api.install('bo2rust')) expect(step.state).toBeTruthy();
        expect((await api.getPackage('bo2rust')).trustApprovalPending).toBe(false);
        expect(primaryAction(await api.getPackage('bo2rust'))).toEqual({ kind: 'play' });
    });
    it.each(['fresh', 'game-missing'] as const)('computes friend and invite joinability from %s inventory', async scenario => {
        const api = new MockApi(0);
        api.setScenario(scenario, 'normal');
        const friends = await api.listFriends();
        const label = scenario === 'fresh' ? 'You own both' : 'Needs Skyrim Special Edition';
        expect(friends.find(f => f.id === 'a'.repeat(64))?.joinability).toEqual({ canJoin: scenario === 'fresh', label });
        expect(friends.find(f => f.id === 'b'.repeat(64))?.joinability).toEqual({ canJoin: false, label: 'Needs Fallout 4' });
        expect((await api.listInvites())[0]?.joinability).toEqual({ canJoin: scenario === 'fresh', label });
        expect(joinability(['skyrim', 'minecraft'], ['skyrim'])).toEqual({ canJoin: false, label: 'Needs Minecraft' });
        expect(joinability(['hl2'], ['hl2'])).toEqual({ canJoin: true, label: 'You own Half-Life 2' });
        friends[0]!.joinability!.label = 'changed';
        expect((await api.listFriends())[0]?.joinability?.label).toBe(label);
    });
    it('returns a detached example profile, and no example identity from the real API', async () => {
        const api = new MockApi(0);
        const profile = await api.getProfile();
        expect(profile).toEqual({ displayName: 'Emma', avatarInitial: 'E', npub: 'npub1exampleidentityonlynotarealkey' });
        profile.displayName = 'changed';
        expect((await api.getProfile()).displayName).toBe('Emma');
        await expect(new TauriApi().getProfile()).rejects.toThrow('Tauri IPC is unavailable.');
    });
});
