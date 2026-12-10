import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TauriApi } from '../src/api/tauri';
import { MockApi } from '../src/api/mock';
import { primaryAction } from '../src/api/policy';
import { ConsentScreen } from '../src/components/setup/ConsentScreen';
import { consentView } from '../src/components/setup/consent';
import type { InstallPlan, ProgressStep } from '../src/api/types';
import { MyGamesContent } from '../src/screens/CatalogScreens';
import { GameCompatibilityTable, UninstallPreview } from '../src/screens/PackageScreen';

const approvalsDigest = '9'.repeat(64);
type Event = { event: 'start' | 'finished' | 'failed' };
class Channel { onmessage: (event: Event) => void = () => {}; }
const digest = 'a'.repeat(64);
const confirmed = { confirmed: true, expectPlan: digest, expectApprovals: approvalsDigest, approveDownload: false, approveNative: false };
async function collect(stream: AsyncIterable<ProgressStep>) { const steps: ProgressStep[] = []; for await (const step of stream) steps.push(step); return steps; }
/** Fake host: records every invoke; streamed commands emit start/finished like src-tauri/src/bridge.rs. */
function setup(handler: (command: string, args?: Record<string, unknown>) => unknown = () => ({})) {
    const invoke = vi.fn(async (command: string, args?: Record<string, unknown>) => {
        const channel = args?.progress as Channel | undefined;
        channel?.onmessage({ event: 'start' });
        try {
            const value = await handler(command, args);
            channel?.onmessage({ event: 'finished' });
            return value;
        }
        catch (error) {
            channel?.onmessage({ event: 'failed' });
            throw error;
        }
    });
    vi.stubGlobal('window', { __TAURI__: { core: { invoke, Channel } } });
    return { api: new TauriApi(), invoke };
}
const manifest = { id: 'skycraft', version: '0.1.2', creator: 'chasmlol (upstream); local nosblox integration by Emma', repo: 'repository/chasmlol/SkyCraft', license: 'MIT', runtimeDownloads: true, runtimeDownloadDescription: 'Runtime downloads', artifacts: [{ id: 'skycraft', sha256: digest, checked_on: '2026-10-05' }], passthrough: { launch: { exe: 'skse64_loader.exe' } } };
const skyrim = { game_id: 'skyrim-se', store: 'steam', path: 'C:\\Fixture', fingerprint: { file_version: '1.7.104.0' }, policy: { offline_modding_allowed: true, online_anti_cheat: false }, ownership_evidence: 'store-manifest; not proof' };
const host = (status: unknown[], games: unknown[] = [skyrim], verified = true) => (command: string) => ({
    package_get: manifest, catalog_list: [manifest, { ...manifest, id: 'other' }],
    games_detect: { games, minecraft_java: { registered: true, note: 'informational placeholder only' } },
    components_list: { components: [{ id: 'skse64', version: '2.3.1', instructions: ['Download the original archive.'], verified }, { id: 'address-library', version: '13', instructions: [], verified }] },
    status,
}[command]);
const deployed = { package: 'skycraft', state: 'deployed', game_root: 'C:\\Fixture', native_approved: true, game_drift: false, session_active: false, session_error: null, approval_error: null };
afterEach(() => vi.unstubAllGlobals());
it('uses exact native Internet host IPC and fails closed on absent capability', async () => {
    const { api, invoke } = setup(command => command === 'port_internet_host_available' ? true : null);
    await expect(api.hostPortInternet('fixture-invite', false)).rejects.toThrow('confirm Internet hosting');
    expect(invoke).not.toHaveBeenCalled();
    await expect(api.internetHostAvailable()).resolves.toBe(true);
    expect(invoke).toHaveBeenLastCalledWith('port_internet_host_available', undefined);
    await api.hostPortInternet('fixture-invite', true);
    expect(invoke).toHaveBeenLastCalledWith('port_host_internet', { inviteId: 'fixture-invite', confirmed: true });
    const beforeJoin = invoke.mock.calls.length;
    await expect(api.joinPortInternet('fixture-invite', false)).rejects.toThrow('confirm Internet joining');
    expect(invoke).toHaveBeenCalledTimes(beforeJoin);
    await api.joinPortInternet('fixture-invite', true);
    expect(invoke).toHaveBeenLastCalledWith('port_join_internet', { inviteId: 'fixture-invite', confirmed: true });
    const unsupported = setup(() => { throw new Error('unknown command'); });
    await expect(unsupported.api.internetHostAvailable()).resolves.toBe(false);
});

it('times only successful native Internet joins and retains the last eight durations in memory', async () => {
    let clock = 100;
    let admit!: () => void;
    let duration = 0;
    vi.stubGlobal('performance', { now: () => clock });
    const { api, invoke } = setup(command => {
        if (command !== 'port_join_internet' || duration < 0) throw new Error('Join refused');
        if (duration === 0) return new Promise<void>(resolve => { admit = resolve; });
        clock += duration;
    });
    await expect(api.joinPortInternet('fixture', false)).rejects.toThrow('confirm Internet joining');
    expect(invoke).not.toHaveBeenCalled();
    const pending = api.joinPortInternet('fixture', true);
    expect(api.recentInternetJoinTimings()).toEqual([]);
    clock += 2150;
    admit(); await pending;
    expect(api.recentInternetJoinTimings()).toEqual([2150]);
    duration = -1;
    await expect(api.joinPortInternet('fixture', true)).rejects.toThrow('Join refused');
    expect(api.recentInternetJoinTimings()).toEqual([2150]);
    for (let i = 1; i <= 9; i += 1) { duration = i * 100; await api.joinPortInternet('fixture', true); }
    expect(api.recentInternetJoinTimings()).toEqual([200, 300, 400, 500, 600, 700, 800, 900]);
    expect(new TauriApi().recentInternetJoinTimings()).toEqual([]);
    expect(invoke.mock.calls.every(([command]) => command === 'port_join_internet')).toBe(true);
});

describe('real Tauri IPC: confirmation flags only after confirmation', () => {
    it('refuses unconfirmed install, launch, uninstall and repair without invoking the host', () => {
        const { api, invoke } = setup();
        expect(() => api.install('skycraft')).toThrow('explicitly confirm');
        expect(() => api.install('skycraft', { ...confirmed, confirmed: false })).toThrow('explicitly confirm');
        expect(() => api.install('skycraft', { ...confirmed, expectPlan: '' })).toThrow('explicitly confirm');
        expect(() => api.install('skycraft', { ...confirmed, expectApprovals: '' })).toThrow('explicitly confirm');
        expect(() => api.launch('skycraft')).toThrow('explicitly confirm');
        expect(() => api.launch('skycraft', { confirmed: false })).toThrow('explicitly confirm');
        expect(() => api.uninstall('skycraft')).toThrow('confirm uninstall');
        expect(() => api.uninstall('skycraft', { removeExternalState: true })).toThrow('confirm uninstall');
        expect(() => api.repair('skycraft', true, false)).toThrow('confirm repair');
        expect(invoke).not.toHaveBeenCalled();
    });
    it('passes the exact digest and only the approvals the user ticked', async () => {
        const { api, invoke } = setup(() => ({ package: 'skycraft', state: 'deployed' }));
        await collect(api.install('skycraft', { ...confirmed, approveNative: true }));
        await collect(api.install('skycraft', confirmed));
        expect(invoke.mock.calls[0]).toEqual(['install', { package: 'skycraft', expectPlan: digest, expectApprovals: approvalsDigest, confirmed: true, approveDownload: false, approveNative: true, progress: expect.any(Channel) }]);
        expect(invoke.mock.calls[1]?.[1]).toMatchObject({ expectPlan: digest, expectApprovals: approvalsDigest, approveDownload: false, approveNative: false });
    });
    it('preserves external state by default and sends removal only on opt-in', async () => {
        const { api, invoke } = setup(() => ({ state: 'restored' }));
        await collect(api.uninstall('skycraft', { removeExternalState: false, confirmed: true }));
        await collect(api.uninstall('skycraft', { removeExternalState: true, confirmed: true }));
        expect(invoke.mock.calls[0]).toEqual(['uninstall', { package: 'skycraft', confirmed: true, removeExternalState: false, progress: expect.any(Channel) }]);
        expect(invoke.mock.calls[1]?.[1]).toMatchObject({ removeExternalState: true });
    });
    it('maps launch, repair, status and verify to the host command names and arguments', async () => {
        const { api, invoke } = setup(command => command === 'verify' ? { state: 'restored', baseline_files: 12, touched_paths: 3, full: false } : command === 'status' ? [] : {});
        await collect(api.launch('skycraft', { confirmed: true }));
        await collect(api.repair('skycraft', true, true));
        await api.status();
        expect(await api.verify('skycraft')).toBe('Verified restored: 12 baseline files, 3 touched paths.');
        expect(invoke.mock.calls.map(c => c[0])).toEqual(['launch', 'repair', 'status', 'verify']);
        expect(invoke.mock.calls[0]?.[1]).toEqual({ package: 'skycraft', confirmed: true, progress: expect.any(Channel) });
        expect(invoke.mock.calls[1]?.[1]).toEqual({ package: 'skycraft', confirmed: true, rollback: true, progress: expect.any(Channel) });
        expect(invoke.mock.calls[2]?.[1]).toBeUndefined();
        expect(invoke.mock.calls[3]?.[1]).toEqual({ package: 'skycraft' });
    });
});
describe('real Tauri IPC: progress and errors', () => {
    it('maps the Channel start event and the CLI result to ProgressSteps', async () => {
        const { api } = setup(() => ({ package: 'skycraft', state: 'deployed', files: 5 }));
        const steps = await collect(api.install('skycraft', confirmed));
        expect(steps.map(s => [s.state, s.percent])).toEqual([['installing', 0], ['installed', 100]]);
        expect(steps[0]?.message).toContain('roll back');
        expect(steps.every(s => s.launchCommandStarted === undefined)).toBe(true);
    });
    it('uses the actual ledger state from the result', async () => {
        const { api } = setup(() => ({ package: 'skycraft', state: 'restored' }));
        expect((await collect(api.repair('skycraft', false, true))).at(-1)?.state).toBe('restored');
        expect((await collect(api.uninstall('skycraft', { removeExternalState: false, confirmed: true }))).map(s => s.state)).toEqual(['restoring', 'restored']);
        const launch = await collect(api.launch('skycraft', { confirmed: true }));
        expect(launch.map(s => s.state)).toEqual(['starting', 'installed']);
        expect(launch.map(s => s.launchCommandStarted)).toEqual([true, undefined]);
        expect(launch.at(-1)?.message).toContain('Session ended');
    });
    it('completes from the result even when the channel sends nothing', async () => {
        const invoke = vi.fn(async () => ({ state: 'deployed' }));
        vi.stubGlobal('window', { __TAURI__: { core: { invoke, Channel } } });
        expect((await collect(new TauriApi().install('skycraft', confirmed))).map(s => s.state)).toEqual(['installed']);
        const launch = await collect(new TauriApi().launch('skycraft', { confirmed: true }));
        expect(launch.map(s => [s.state, s.launchCommandStarted])).toEqual([['installed', undefined]]);
    });
    it('surfaces the CLI code and message verbatim after the start step', async () => {
        const { api } = setup(() => { throw 'PLAN_CHANGED: The installation plan changed or is incomplete. (CLI exit 1)'; });
        const seen: ProgressStep[] = [];
        await expect((async () => { for await (const step of api.install('skycraft', confirmed)) seen.push(step); })()).rejects.toThrow('PLAN_CHANGED: The installation plan changed or is incomplete. (CLI exit 1)');
        expect(seen.map(s => s.state)).toEqual(['installing']);
    });
    it('surfaces non-streamed errors, including an elevated process refusal', async () => {
        const { api } = setup(() => { throw 'ELEVATED_PROCESS: Run nosblox unelevated; never elevate deployment or launch'; });
        await expect(api.planInstall('skycraft')).rejects.toThrow('ELEVATED_PROCESS');
        await expect(api.getPackage('skycraft')).rejects.toThrow('ELEVATED_PROCESS');
    });
    it('reports missing IPC instead of falling back to mock data', async () => {
        vi.stubGlobal('window', {});
        await expect(new TauriApi().listCatalog()).rejects.toThrow('Tauri IPC is unavailable');
    });
});
describe('real Tauri IPC: manual files and plan', () => {
    it('sends the typed path without ever establishing a pin', async () => {
        const { api, invoke } = setup(command => command === 'components_list' ? { components: [{ id: 'skse64', version: '2.3.1', instructions: ['original archive'], verified: true }] } : { component: 'skse64', sanity: 'passed' });
        expect(await api.importManualFile('skse64', '  C:\\Downloads\\original.7z  ')).toEqual({ id: 'skse64', title: 'SKSE 2.3.1', name: 'SKSE', instructions: 'original archive', verified: true, cached: true, satisfiedInPlace: false });
        expect(invoke.mock.calls[0]).toEqual(['component_import_any', { component: 'skse64', path: 'C:\\Downloads\\original.7z' }]);
        expect(JSON.stringify(invoke.mock.calls)).not.toMatch(/establish|acquired/i);
    });
    it('rejects an empty path locally and surfaces an unresolved pin from the CLI', async () => {
        const { api, invoke } = setup(() => { throw 'UNRESOLVED_PIN: Supply your legitimate acquisition to establish the first pin (CLI exit 1)'; });
        await expect(api.importManualFile('skse64', '   ')).rejects.toThrow('absolute path');
        expect(invoke).not.toHaveBeenCalled();
        await expect(api.importManualFile('skse64', 'C:\\Downloads\\original.7z')).rejects.toThrow('UNRESOLVED_PIN');
    });
    it('maps the full real plan without hiding overwrites or approvals', async () => {
        const download = { filename: 'SkyCraft-0.1.2.zip', size: 25111237, source_url: 'official release page', sha256: digest };
        const native = { name: 'Data/SKSE/Plugins/SkyCraft.dll', size: 4, source: 'official release page', sha256: 'b'.repeat(64) };
        const { api, invoke } = setup(() => ({ package: 'skycraft', digest, approvals_digest: approvalsDigest, game_root: 'C:\\Fixture', adds: ['Data/SKSE/Plugins/SkyCraft.dll'], overwrites: ['Data/existing.ini'], created_directories: ['Data/SKSE'], external_state: ['localappdata\\SkyCraft: worlds'], missing_components: [], required_approvals: { download: [download], native: [native] } }));
        const plan = await api.planInstall('skycraft');
        expect(invoke.mock.calls[0]).toEqual(['install_plan', { package: 'skycraft' }]);
        expect(plan).toMatchObject({ digest, approvalsDigest, gameRoot: 'C:\\Fixture', adds: ['Data/SKSE/Plugins/SkyCraft.dll', 'Data/SKSE/ (new folder)'], overwrites: ['Data/existing.ini'], externalState: ['localappdata\\SkyCraft: worlds'], missing: [], trustApprovalRequired: true, downloadApprovalRequired: true, downloads: [download], nativeApprovals: [native] });
    });
});
describe('real Tauri IPC: honest package mapping', () => {
    it('shows SkyCraft only, from the manifest, with real state and no example data', async () => {
        const { api } = setup(host([deployed]));
        const catalog = await api.listCatalog();
        expect(catalog.map(p => p.id)).toEqual(['skycraft']);
        expect(catalog[0]).toMatchObject({ title: 'SkyCraft', repo: 'SkyCraft', author: manifest.creator, example: false, featured: true, maturity: null, state: 'installed', trust: 'Unverified', trustApprovalPending: false, gamePresent: true, lastPlayedAt: null, ownedGameIds: ['skyrim'], missingGameIds: [], tipRecipientCount: 0, interrupted: false, gameVersion: '1.7.104.0', launchCommand: 'C:\\Fixture\\skse64_loader.exe', sha256: digest, version: '0.1.2', licence: 'MIT' });
        expect(catalog[0]?.components.map(c => c.title)).toEqual(['SKSE 2.3.1', 'Address Library 13']);
        expect(primaryAction(catalog[0]!)).toEqual({ kind: 'play' });
    });
    it('keeps trust Unverified even after local approval, and Blocked only for a revoked hash', async () => {
        expect((await setup(host([deployed])).api.getPackage('skycraft')).trust).toBe('Unverified');
        const revoked = await setup(host([{ ...deployed, native_approved: false, approval_error: 'REVOKED_HASH: blocked locally' }])).api.getPackage('skycraft');
        expect(revoked).toMatchObject({ trust: 'Blocked', trustApprovalPending: true });
        expect(primaryAction(revoked).kind).toBe('blocked');
    });
    it('maps fresh, playing, drift and restored ledgers', async () => {
        const fresh = await setup(host([], [], false)).api.getPackage('skycraft');
        expect(fresh).toMatchObject({ state: 'fresh', gamePresent: false, ownedGameIds: [], missingGameIds: ['skyrim'], trustApprovalPending: true, ready: false, launchCommand: undefined });
        expect(primaryAction(fresh).kind).toBe('get-game');
        expect((await setup(host([{ ...deployed, session_active: true }])).api.getPackage('skycraft')).state).toBe('playing');
        expect((await setup(host([{ ...deployed, game_drift: true }])).api.getPackage('skycraft')).state).toBe('drift-blocked');
        expect((await setup(host([{ ...deployed, state: 'restored' }])).api.getPackage('skycraft')).state).toBe('restored');
    });
    it.each([['applying', 'installing'], ['restoring', 'restoring'], ['planned', 'installing'], ['failed', 'installing']])('marks an interrupted %s ledger for repair', async (ledger, state) => {
        const pkg = await setup(host([{ ...deployed, state: ledger }])).api.getPackage('skycraft');
        expect(pkg).toMatchObject({ interrupted: true, state });
        expect(primaryAction(pkg)).toMatchObject({ kind: 'blocked', reason: expect.stringContaining('repair') });
    });
    it('blocks every action and points to CLI recovery when the game session cannot be verified', async () => {
        const unverified = 'SESSION_UNVERIFIED: keeper is gone and the game process cannot be verified';
        const pkg = await setup(host([{ ...deployed, session_active: false, session_error: unverified }])).api.getPackage('skycraft');
        expect(pkg).toMatchObject({ state: 'installed', sessionError: unverified });
        expect(primaryAction(pkg)).toMatchObject({ kind: 'blocked', reason: expect.stringContaining('nosblox recover-sessions skycraft --confirm-closed') });
        expect(primaryAction({ ...pkg, interrupted: true, state: 'installing' })).toMatchObject({ reason: expect.stringContaining('recover-sessions') });
        expect((await setup(host([deployed])).api.getPackage('skycraft')).sessionError).toBeUndefined();
    });
    it('maps detected games without granting ownership', async () => {
        const games = await setup(host([], [skyrim, { ...skyrim, game_id: 'deadlock', policy: { offline_modding_allowed: false, online_anti_cheat: true } }])).api.detectGames();
        expect(games.map(g => [g.id, g.title, g.source, g.policy])).toEqual([['skyrim', 'Skyrim Special Edition', 'Steam', 'allowed'], ['deadlock', 'Deadlock', 'Steam', 'mods-off'], ['minecraft', 'Minecraft Java', 'Microsoft Store', 'allowed']]);
        expect(games[0]?.note).toContain('not proof');
    });
    it('shows detected and recorded installation folders in My games without extra reads', async () => {
        const { api, invoke } = setup(host([{ ...deployed, game_root: 'D:\\Recorded & verified' }]));
        const [catalog, games] = await Promise.all([api.listCatalog(), api.detectGames()]);
        const html = renderToStaticMarkup(React.createElement(MyGamesContent, {
            load: { status: 'ready', data: { catalog, games } }, open: () => {}, retry: () => {},
        }));
        const locations = html.slice(html.indexOf('<summary>Installation locations</summary>'), html.indexOf('</details>'));
        expect(locations).toContain('<code>C:\\Fixture</code>');
        expect(locations).toContain('<code>D:\\Recorded &amp; verified</code>');
        expect(locations).toMatch(/Minecraft Java.*Folder not reported/);
        expect(invoke.mock.calls.map(([command]) => command).sort()).toEqual(['catalog_list', 'components_list', 'games_detect', 'status']);
    });
    it('does not report removed or missing recorded installation roots', async () => {
        for (const status of [{ ...deployed, state: 'restored' }, { ...deployed, game_missing: true }]) {
            const { api } = setup(host([status]));
            expect((await api.listCatalog())[0]?.installLocation).toBeUndefined();
        }
    });
    it('renders only validated removal counts from read-only installed status', async () => {
        const uninstall_preview = { remove: 5, restore: 2, keep: 3, hidden_path: 'C:\\Fixture\\private' };
        const { api, invoke } = setup(host([{ ...deployed, uninstall_preview }]));
        const preview = (await api.getPackage('skycraft')).uninstallPreview!;
        expect(preview).toEqual({ remove: 5, restore: 2, keep: 3 });
        const html = renderToStaticMarkup(React.createElement(UninstallPreview, { counts: preview }));
        expect(html).toContain('Remove package-added files: 5');
        expect(html).toContain('Restore original files: 2');
        expect(html).toContain('Keep files already present before setup: 3');
        expect(html).not.toContain('private');
        expect(invoke.mock.calls.every(([command]) => command !== 'uninstall')).toBe(true);
        for (const status of [
            { ...deployed, uninstall_preview: { ...uninstall_preview, restore: -1 } },
            { ...deployed, uninstall_preview: { ...uninstall_preview, keep: '3' } },
            { ...deployed, state: 'restored', uninstall_preview },
            { ...deployed, game_missing: true, uninstall_preview },
        ]) {
            expect((await setup(host([status])).api.getPackage('skycraft')).uninstallPreview).toBeUndefined();
        }
    });
    it('shows an official release affordance only for a matching recorded tag and opens by package ID', async () => {
        const repo = 'https://github.com/owner/example';
        const release = { source_repo: repo, source_url: `${repo}/releases/tag/v0.1.2` };
        const { api, invoke } = setup(command => command === 'package_get'
            ? { ...manifest, repo, provenance: [release] } : host([])(command));
        expect((await api.getPackage('skycraft')).hasOfficialReleasePage).toBe(true);
        await api.openPackageReleasePage('skycraft');
        expect(invoke).toHaveBeenLastCalledWith('package_open_release_page', { package: 'skycraft' });
        for (const source_url of [release.source_url + '?next=outside', `${repo}/releases/tag/v0.1.1`, 'file:///local']) {
            const fixture = setup(command => command === 'package_get'
                ? { ...manifest, repo, provenance: [{ ...release, source_url }] } : host([])(command));
            expect((await fixture.api.getPackage('skycraft')).hasOfficialReleasePage).toBeUndefined();
        }
    });
    it('lists canonical game requirements without treating an unpinned port version as compatible', async () => {
        const nativePort = { ...manifest, id: 'bo2rust', requires: { games: [] }, port: { content_modes: [{ requires: [
            { game_id: 'black-ops-2', role: 'content-source', versions: ['*'] },
            { game_id: 'bad-fixture', role: 'host', versions: ['https://fixture.invalid/game'] },
        ] }] } };
        const managed = { ...manifest, requires: { games: [{ game_id: 'skyrim-se', role: 'host', versions: ['1.7.104.0'] }] } };
        const { api, invoke } = setup(command => command === 'catalog_list' ? [managed, nativePort] : host([])(command));
        const [first, second] = await api.listCatalog();
        expect(first?.gameRequirements).toEqual([{ game: 'Skyrim Special Edition', role: 'host', versions: ['1.7.104.0'] }]);
        expect(second?.gameRequirements).toEqual([{ game: 'Black Ops II', role: 'content-source', versions: ['*'] }]);
        const html = renderToStaticMarkup(React.createElement(GameCompatibilityTable, { requirements: second!.gameRequirements! }));
        expect(html).toContain('Required game files');
        expect(html).toContain('No version pinned');
        expect(html).toContain('do not imply every version works');
        expect(html).not.toContain('fixture.invalid');
        expect(invoke.mock.calls.map(([command]) => command).sort()).toEqual(['catalog_list', 'components_list', 'games_detect', 'status']);
    });
    it('reads empty cached friends and refuses unsupported payment and settings actions', async () => {
        const { api, invoke } = setup(() => null);
        expect(await api.listFriends()).toEqual([]); expect(await api.listInvites()).toEqual([]); expect(await api.resolveTipRecipients('skycraft')).toEqual([]);
        await expect(api.payTip('nwc')).rejects.toThrow('no real backend');
        await expect(api.saveSettings(await api.getSettings())).rejects.toThrow('no real backend');
        expect(invoke.mock.calls).toEqual([['social_get', undefined], ['social_get', undefined]]);
    });
    it('accepts only exact catalog platform tokens in the existing listing response', async () => {
        const managed = { ...manifest, listedPlatforms: ['windows'] };
        const nativePort = { ...manifest, id: 'bo2rust', listedPlatforms: ['macos', 'unrecognized'] };
        const { api } = setup(command => command === 'catalog_list' ? [managed, nativePort] : host([])(command));
        const [first, second] = await api.listCatalog();
        expect(first?.listedPlatforms).toEqual(['windows']);
        expect(second?.listedPlatforms).toBeUndefined();
    });
});
describe('real install plan on the consent screen', () => {
    const base: InstallPlan = { packageId: 'skycraft', adds: ['Data/SKSE/Plugins/SkyCraft.dll'], overwrites: [], externalState: ['localappdata\\SkyCraft: worlds'], firstLaunch: ['Prism may ask for sign-in.'], missing: [], trustApprovalRequired: false, digest, approvalsDigest, gameRoot: 'C:\\Fixture', downloadApprovalRequired: false, downloads: [], nativeApprovals: [] };
    const render = (plan: InstallPlan) => renderToStaticMarkup(React.createElement(ConsentScreen, { plan, mock: false, facts: [], onHowChecks: () => {}, onAgree: () => {}, onGoBack: () => {}, onNotNow: () => {} }));
    const gate = (plan: InstallPlan, mock = false) => consentView(plan, { mock }).gate;
    it('shows the whole plan and sends every required approval with the one Agree click', () => {
        const plan: InstallPlan = { ...base, overwrites: ['Data/existing.ini'], trustApprovalRequired: true, downloadApprovalRequired: true, downloads: [{ filename: 'SkyCraft-0.1.2.zip', size: 25111237, source_url: 'official release page', sha256: digest }], nativeApprovals: [{ name: 'SkyCraft.dll', size: 4, source: 'official release page', sha256: 'b'.repeat(64) }] };
        const html = render(plan);
        for (const text of ['C:\\Fixture', 'Data/SKSE/Plugins/SkyCraft.dll', 'Data/existing.ini', 'localappdata\\SkyCraft: worlds', 'SkyCraft-0.1.2.zip', '25,111,237 bytes', 'official release page', 'b'.repeat(64), 'downloads exactly the files listed', 'approves running these exact native file hashes'])
            expect(html, text).toContain(text);
        expect(html).not.toContain('type="checkbox"');
        expect(gate(plan)).toEqual({ kind: 'ready', confirmation: { confirmed: true, expectPlan: digest, expectApprovals: approvalsDigest, approveDownload: true, approveNative: true } });
    });
    it('needs no approval line when nothing requires approval, but still needs a digest', () => {
        const html = render(base);
        expect(html).not.toContain('approves running');
        expect(html).toContain('Nothing is overwritten.');
        expect(gate(base)).toEqual({ kind: 'ready', confirmation: { confirmed: true, expectPlan: digest, expectApprovals: approvalsDigest, approveDownload: false, approveNative: false } });
        expect(gate({ ...base, digest: null }).kind).toBe('digest');
        expect(gate({ ...base, approvalsDigest: null }).kind).toBe('digest');
        expect(gate({ ...base, approvalsDigest: undefined }).kind).toBe('digest');
    });
    it('lists missing requirements and lets the button lead back to them', () => {
        const plan = { ...base, digest: null, missing: ['skse64: pin unresolved; establish separately with Emma'] };
        expect(render(plan)).toContain('skse64: pin unresolved');
        expect(render(plan)).toContain('Go back to Get the files');
        expect(gate(plan).kind).toBe('missing');
    });
    it('keeps the original mock rule: no digest needed', () => {
        expect(gate({ ...base, digest: undefined, trustApprovalRequired: true }, true).kind).toBe('ready');
        expect(gate({ ...base, digest: undefined, trustApprovalRequired: true }, false).kind).toBe('digest');
    });
});
describe('mock typed manual path', () => {
    it.each(['', '   ', 'relative.7z', 'C:relative.7z', '/unix/file', '\\\\server'])('rejects a path that is not absolute Windows: %s', async path => {
        await expect(new MockApi(0).importManualFile('skse', path)).rejects.toThrow('absolute Windows');
    });
    it.each(['C:\\Downloads\\skse.7z', 'd:/Downloads/skse.7z', '\\\\server\\share\\skse.7z'])('accepts %s', async path => {
        expect((await new MockApi(0).importManualFile('skse', path)).verified).toBe(true);
    });
});
