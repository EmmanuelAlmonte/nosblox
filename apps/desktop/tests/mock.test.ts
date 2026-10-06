import { describe, expect, it } from 'vitest';
import { MockApi } from '../src/api/mock';
import { TauriApi } from '../src/api/tauri';
import type { LauncherApi, ProgressStep, Scenario } from '../src/api/types';
async function collect(stream: AsyncIterable<ProgressStep>) { const result: ProgressStep[] = []; for await (const step of stream)
    result.push(step); return result; }
async function ready(api: LauncherApi) { await api.importManualFile('skse'); await api.importManualFile('address-library'); }
describe('LauncherApi mock contract', () => {
    it('returns detached fixtures with verified release metadata', async () => {
        const api: LauncherApi = new MockApi(0);
        const catalog = await api.listCatalog();
        expect(catalog).toHaveLength(8);
        expect(await api.getPackage('skycraft')).toMatchObject({ version: '0.1.2', author: 'chasmlol', licence: 'MIT', sha256: '1133ecde384d70d5261cbc9ba149bc7b544e1653b78846a1623b56241bb392c3' });
        catalog[0]!.title = 'changed';
        expect((await api.getPackage('skycraft')).title).toBe('SkyCraft');
    });
    it('contains only static recon inventory and anti-cheat policy', async () => {
        const api = new MockApi(0);
        const games = await api.detectGames();
        expect(games).toHaveLength(9);
        expect(games.find(g => g.id === 'skyrim')?.version).toBe('1.7.104.0');
        expect(games.find(g => g.id === 'minecraft')).toMatchObject({ version: 'account', note: expect.stringContaining('placeholder') });
        expect(games.filter(g => g.policy === 'mods-off').map(g => g.title)).toEqual(['Rainbow Six Siege', 'Deadlock', 'HELLDIVERS 2']);
    });
    it('plans exactly five Data-relative files and preserves external state', async () => {
        const plan = await new MockApi(0).planInstall('skycraft');
        expect(plan.adds).toHaveLength(5);
        expect(plan.adds.every(p => p.startsWith('Data/'))).toBe(true);
        expect(plan.overwrites).toEqual([]);
        expect(plan.missing).toHaveLength(2);
        expect(plan.externalState.join(' ')).toContain('%LOCALAPPDATA%\\SkyCraft');
        expect(plan.firstLaunch.join(' ')).toContain('11.1.1');
    });
    it('represents a port outside the original game installation', async () => {
        const pkg = await new MockApi(0).getPackage('bo2rust');
        expect(pkg.kind).toBe('port');
        expect(pkg.isLocal).toBe(true);
        expect(pkg.port?.host).toContain('t6-session');
        expect(pkg.port?.join).toContain('launch configuration');
        expect(pkg.sha256).toBeNull();
    });
    it('simulates manual verification without real pins', async () => { const api = new MockApi(0); expect((await api.importManualFile('skse')).verified).toBe(true); expect((await api.planInstall('skycraft')).missing).toHaveLength(1); await expect(api.importManualFile('unknown')).rejects.toThrow('Unknown component'); });
    it('returns example friends, invites and a mock send result', async () => { const api = new MockApi(0); expect(await api.listFriends()).toHaveLength(4); expect(await api.listInvites()).toHaveLength(1); expect(await api.sendInvite('alex', 'skycraft')).toBe('Invite sent.'); await expect(api.sendInvite('unknown', 'skycraft')).rejects.toThrow('Friend not found'); });
    it('accepts and dismisses invites through the API', async () => { const api = new MockApi(0); expect(await api.respondInvite('incoming', true)).toBe('skycraft'); expect(await api.listInvites()).toEqual([]); api.setScenario('fresh', 'normal'); expect(await api.respondInvite('incoming', false)).toBeNull(); });
    it('keeps settings in memory and returns detached copies', async () => { const api = new MockApi(0); const settings = await api.getSettings(); expect(settings.allowance).toBe(false); expect(settings.friendsVisibility).toBe('private'); settings.friendsVisibility = 'published'; await api.saveSettings(settings); settings.relays.length = 0; expect((await api.getSettings()).relays).toHaveLength(3); expect((await new MockApi(0).getSettings()).friendsVisibility).toBe('private'); });
    it('offers loading, empty and error review states', async () => { const api = new MockApi(0); api.setScenario('fresh', 'empty'); expect(await api.listCatalog()).toEqual([]); expect(await api.listFriends()).toEqual([]); expect(await api.detectGames()).toEqual([]); api.setScenario('fresh', 'error'); await expect(api.getSettings()).rejects.toThrow('Could not load'); api.setScenario('fresh', 'loading'); let settled = false; void api.listCatalog().then(() => { settled = true; }); await Promise.resolve(); expect(settled).toBe(false); });
    it('fails unknown packages with a remedy', async () => { await expect(new MockApi(0).getPackage('unknown')).rejects.toThrow('Return to Discover'); });
});
describe('install, session and restore state machines', () => {
    it('checks, backs up, installs and verifies before playing', async () => { const api = new MockApi(0); await ready(api); expect((await collect(api.install('skycraft'))).map(s => s.state)).toEqual(['checking', 'backing-up', 'installing', 'verifying', 'installed']); expect((await collect(api.launch('skycraft'))).map(s => s.state)).toEqual(['starting', 'playing']); });
    it('does not install before manual requirements', async () => { await expect(collect(new MockApi(0).install('skycraft'))).rejects.toThrow('Manual files still needed'); });
    it('does not launch a fresh package', async () => { await expect(collect(new MockApi(0).launch('skycraft'))).rejects.toThrow('Install it first'); });
    it('rolls back a failed install and never starts a game', async () => { const api = new MockApi(0); api.setScenario('install-failed', 'normal'); const steps = await collect(api.install('skycraft')); expect(steps.map(s => s.state)).toEqual(['checking', 'backing-up', 'installing', 'rolling-back', 'rolled-back']); expect((await api.getPackage('skycraft')).state).toBe('rolled-back'); await expect(collect(api.launch('skycraft'))).rejects.toThrow('not ready'); });
    it('blocks drift before starting and allows restoration', async () => { const api = new MockApi(0); api.setScenario('drift', 'normal'); await expect(collect(api.launch('skycraft'))).rejects.toThrow('Version mismatch'); expect((await collect(api.uninstall('skycraft'))).at(-1)?.state).toBe('restored'); });
    it.each(['playing', 'game-running'] as Scenario[])('blocks uninstall with a live session: %s', async (scenario) => { const api = new MockApi(0); api.setScenario(scenario, 'normal'); await expect(collect(api.uninstall('skycraft'))).rejects.toThrow('still running'); expect((await api.getPackage('skycraft')).state).toBe('playing'); });
    it('keeps external state by default', async () => { const api = new MockApi(0); api.setScenario('installed', 'normal'); const steps = await collect(api.uninstall('skycraft')); expect(steps.map(s => s.state)).toEqual(['restoring', 'restored']); expect(steps.at(-1)?.message).toContain('kept'); });
    it('removes external state only with explicit opt-in', async () => { const api = new MockApi(0); api.setScenario('installed', 'normal'); expect((await collect(api.uninstall('skycraft', { removeExternalState: true }))).at(-1)?.message).toContain('your choice'); });
    it('blocks install and launch when the game is missing', async () => { const api = new MockApi(0); api.setScenario('game-missing', 'normal'); await expect(api.planInstall('skycraft')).rejects.toThrow('Install Skyrim Special Edition, then check again.'); await expect(collect(api.install('skycraft'))).rejects.toThrow('Install Skyrim Special Edition, then check again.'); await expect(collect(api.launch('skycraft'))).rejects.toThrow('Install Skyrim Special Edition, then check again.'); });
    it('can launch or restore a completed install recovered after reboot', async () => { const api = new MockApi(0); api.setScenario('recovered', 'normal'); expect((await api.getPackage('skycraft')).state).toBe('recovered'); expect((await collect(api.launch('skycraft'))).at(-1)?.state).toBe('playing'); api.setScenario('recovered', 'normal'); expect((await collect(api.uninstall('skycraft'))).at(-1)?.state).toBe('restored'); });
    it('rejects concurrent installs', async () => { const api = new MockApi(0); await ready(api); const first = api.install('skycraft')[Symbol.asyncIterator](); await first.next(); await expect(collect(api.install('skycraft'))).rejects.toThrow('busy'); while (!(await first.next()).done) { /* consume the original stream */ } });
    it('invalidates a stream when a scenario changes', async () => { const api = new MockApi(0); await ready(api); const stream = api.install('skycraft')[Symbol.asyncIterator](); await stream.next(); api.setScenario('fresh', 'normal'); await expect(stream.next()).rejects.toThrow('review scenario changed'); expect((await api.getPackage('skycraft')).state).toBe('fresh'); });
    it('enforces Reviewed only and Blocked before install and launch', async () => { const api = new MockApi(0); const settings = await api.getSettings(); settings.trustPolicy = 'reviewed-only'; await api.saveSettings(settings); await expect(api.planInstall('skycraft')).rejects.toThrow('Reviewed'); await expect(collect(api.install('skycraft'))).rejects.toThrow('Reviewed'); await expect(collect(api.launch('skycraft'))).rejects.toThrow('Reviewed'); settings.trustPolicy = 'approve-version'; await api.saveSettings(settings); await expect(api.planInstall('owcraft')).rejects.toThrow('blocked'); });
    it('restores an installed release even after policy tightens', async () => { const api = new MockApi(0); api.setScenario('installed', 'normal'); const settings = await api.getSettings(); settings.trustPolicy = 'reviewed-only'; await api.saveSettings(settings); expect((await collect(api.uninstall('skycraft'))).at(-1)?.state).toBe('restored'); });
});
describe('TauriApi stays unwired', () => {
    it('throws the exact stub error for every method', () => {
        const api = new TauriApi();
        const calls = [() => api.listCatalog(), () => api.getPackage('skycraft'), () => api.detectGames(), () => api.planInstall('skycraft'), () => api.importManualFile('skse'), () => api.install('skycraft'), () => api.launch('skycraft'), () => api.uninstall('skycraft'), () => api.listFriends(), () => api.listInvites(), () => api.sendInvite('alex', 'skycraft'), () => api.respondInvite('incoming', true), () => api.resolveTipRecipients('skycraft'), () => api.prepareTip({ amount: 500, comment: '', visibility: 'public' }), () => api.payTip('qr'), () => api.getSettings(), () => api.saveSettings({} as never)];
        for (const call of calls)
            expect(call).toThrow('not wired yet');
    });
});
