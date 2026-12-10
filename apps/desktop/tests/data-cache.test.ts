import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TauriApi } from '../src/api/tauri';
import { MockApi } from '../src/api/mock';
import { ReadCache, recall, remember } from '../src/api/cache';
import { PORT_ID } from '../src/api/ports';
import { PortSection, portMemo, usePortSetup } from '../src/components/PortSetup';
import type { LauncherApi } from '../src/api/types';
/** BO2Rust's setup section on its item page, as the page draws it. */
function PortSetup({ api, id }: { api: LauncherApi; id: string; notify: () => void }) { return React.createElement(PortSection, { port: usePortSetup(api, id, () => {}, true) }); }
import { Discover } from '../src/screens/CatalogScreens';
import { Home } from '../src/screens/HomeScreen';
import type { ProgressStep } from '../src/api/types';

const approvalsDigest = '9'.repeat(64);

// Stale-while-revalidate reads (src/api/cache.ts): every CLI read costs 1–2 s in the real window.
class Channel { onmessage: (event: { event: string }) => void = () => {}; }
const digest = 'a'.repeat(64);
const manifest = { id: 'skycraft', version: '0.1.2', creator: 'chasmlol', repo: 'repository/chasmlol/SkyCraft', license: 'MIT', runtimeDownloads: true, runtimeDownloadDescription: 'Runtime downloads', artifacts: [{ id: 'skycraft', sha256: digest, checked_on: '2026-10-05' }], passthrough: { launch: { exe: 'skse64_loader.exe' } } };
const skyrim = { game_id: 'skyrim-se', store: 'steam', path: 'C:\\Fixture', fingerprint: { file_version: '1.7.104.0' }, policy: { offline_modding_allowed: true, online_anti_cheat: false }, ownership_evidence: 'store-manifest; not proof' };
const ledger = (state: string) => [{ package: 'skycraft', state, game_root: 'C:\\Fixture', native_approved: true, game_drift: false, session_active: false, session_error: null, approval_error: null }];
const replies = (state: () => string): Record<string, () => unknown> => ({
    catalog_list: () => [manifest], package_get: () => manifest,
    games_detect: () => ({ games: [skyrim], minecraft_java: { registered: false } }),
    components_list: () => ({ components: [{ id: 'skse64', version: '2.3.1', verified: true }] }),
    status: () => ledger(state()),
    install: () => ({ state: 'deployed' }),
});
/** Fake host. `hold` keeps a command pending until released, to prove a read did not wait for it. */
function host(table: Record<string, () => unknown>) {
    const held = new Map<string, (() => void)[]>();
    const holding = new Set<string>();
    const invoke = vi.fn(async (command: string, args?: Record<string, unknown>) => {
        (args?.progress as Channel | undefined)?.onmessage({ event: 'start' });
        if (holding.has(command)) await new Promise<void>(resolve => held.set(command, [...(held.get(command) ?? []), resolve]));
        const reply = table[command];
        if (!reply) throw new Error(`unexpected ${command}`);
        return reply();
    });
    vi.stubGlobal('window', { __TAURI__: { core: { invoke, Channel } } });
    return {
        api: new TauriApi(), invoke,
        hold: (command: string) => holding.add(command),
        release: (command: string) => { holding.delete(command); for (const resolve of held.get(command) ?? []) resolve(); held.delete(command); },
        count: (command: string) => invoke.mock.calls.filter(([name]) => name === command).length,
    };
}
const settle = () => new Promise(resolve => setTimeout(resolve, 0));
async function drain(stream: AsyncIterable<ProgressStep>) { for await (const _ of stream) void _; }
let clock = 1_000_000;
afterEach(() => { vi.unstubAllGlobals(); vi.restoreAllMocks(); });
const advance = (ms: number) => { clock += ms; };
const useClock = () => vi.spyOn(Date, 'now').mockImplementation(() => clock);

describe('TauriApi: stale-while-revalidate reads', () => {
    it('a second listCatalog returns the cached catalog without waiting for the CLI, then refreshes it', async () => {
        useClock();
        const { api, hold, release, count } = host(replies(() => 'restored'));
        const first = await api.listCatalog();
        expect(count('games_detect')).toBe(1);
        advance(5_000);
        // Every CLI read now hangs; the cached answer still arrives.
        for (const command of ['catalog_list', 'games_detect', 'components_list', 'status']) hold(command);
        const second = await Promise.race([api.listCatalog(), new Promise(resolve => setTimeout(() => resolve('waited'), 50))]);
        expect(second).toEqual(first);
        await settle();
        // The background refresh started for each read, once.
        expect(count('catalog_list')).toBe(2);
        expect(count('games_detect')).toBe(2);
        for (const command of ['catalog_list', 'games_detect', 'components_list', 'status']) release(command);
    });
    it('a read younger than FRESH_MS is served without another CLI call', async () => {
        useClock();
        const { api, count } = host(replies(() => 'restored'));
        await api.listCatalog();
        await api.listCatalog();
        await api.detectGames();
        expect(count('catalog_list')).toBe(1);
        expect(count('games_detect')).toBe(1);
    });
    it('concurrent games_detect reads share one invoke (listCatalog, detectGames, getPackage)', async () => {
        const { api, hold, release, count } = host(replies(() => 'restored'));
        hold('games_detect');
        const all = Promise.all([api.listCatalog(), api.detectGames(), api.getPackage('skycraft')]);
        await settle();
        release('games_detect');
        const [catalog, games, pkg] = await all;
        expect(count('games_detect')).toBe(1);
        expect(count('status')).toBe(1);
        expect(catalog[0]!.state).toBe('restored');
        expect(games[0]!.id).toBe('skyrim');
        expect(pkg.gamePresent).toBe(true);
    });
    it('install invalidates: the next read waits for the CLI and shows installed, never the old state', async () => {
        useClock();
        let state = 'restored';
        const table = replies(() => state);
        table.install = () => { state = 'deployed'; return { state: 'deployed' }; };
        const { api, count } = host(table);
        const changes = vi.fn();
        api.onDataChange(changes);
        expect((await api.getPackage('skycraft')).state).toBe('restored');
        const generation = api.dataGeneration();
        await drain(api.install('skycraft', { confirmed: true, expectPlan: digest, expectApprovals: approvalsDigest, approveDownload: false, approveNative: false }));
        expect(api.dataGeneration()).toBe(generation + 1);
        expect(changes).toHaveBeenCalled();
        // No time passed, so without invalidation this would be the cached 'restored'.
        expect((await api.getPackage('skycraft')).state).toBe('installed');
        expect(count('status')).toBe(2);
        // games_detect is not changed by an install and stays cached.
        expect(count('games_detect')).toBe(1);
    });
    it('a read in flight during the action is not kept after the invalidation', async () => {
        let state = 'restored';
        const table = replies(() => state);
        table.install = () => { state = 'deployed'; return { state: 'deployed' }; };
        const { api, hold, release, count } = host(table);
        hold('status');
        const early = api.status();
        await settle();
        await drain(api.install('skycraft', { confirmed: true, expectPlan: digest, expectApprovals: approvalsDigest, approveDownload: false, approveNative: false }));
        release('status');
        await early;
        expect((await api.status())[0]!.state).toBe('deployed');
        expect(count('status')).toBe(2);
    });
    it('BO2Rust actions invalidate its port status and folders', async () => {
        useClock();
        let built = false;
        const status = () => ({ package: PORT_ID, runtime: { built } });
        const { api, count } = host({ port_status: status, port_folders_get: () => ({ source: null }), port_prepare: () => { built = true; return {}; }, port_folder_set: () => ({ source: 'C:\\BO2Rust' }) });
        expect(await api.getPortStatus(PORT_ID)).toMatchObject({ runtime: { built: false } });
        expect(await api.getPortStatus(PORT_ID)).toMatchObject({ runtime: { built: false } });
        expect(count('port_status')).toBe(1);
        await api.preparePort(PORT_ID, { confirmed: true });
        expect(await api.getPortStatus(PORT_ID)).toMatchObject({ runtime: { built: true } });
        await api.getPortFolders(PORT_ID);
        await api.setPortFolder(PORT_ID, 'source', 'C:\\BO2Rust');
        await api.getPortFolders(PORT_ID);
        expect(count('port_folders_get')).toBe(2);
    });
    it('a background refresh with different data notifies listeners; the same data does not', async () => {
        useClock();
        let state = 'restored';
        const { api } = host(replies(() => state));
        const changes = vi.fn();
        api.onDataChange(changes);
        await api.status();
        advance(5_000);
        await api.status();
        await settle();
        expect(changes).not.toHaveBeenCalled();
        state = 'deployed';
        advance(5_000);
        expect((await api.status())[0]!.state).toBe('restored');
        await settle();
        expect(changes).toHaveBeenCalledTimes(1);
        expect((await api.status())[0]!.state).toBe('deployed');
    });
    it('a failed first read is not cached; a failed background refresh keeps the last value', async () => {
        let fail = true;
        let now = 0;
        const cache = new ReadCache(() => now);
        const read = () => cache.read('k', async () => { if (fail) throw new Error('CLI failed'); return 1; });
        await expect(read()).rejects.toThrow('CLI failed');
        fail = false;
        expect(await read()).toBe(1);
        fail = true;
        now = 10_000;
        expect(await read()).toBe(1);
        await settle();
        expect(await read()).toBe(1);
    });
});

describe('screens: revisits render cached data at once', () => {
    it('the BO2Rust steps show "Checking BO2Rust…" only on the first visit', async () => {
        const { api } = host({});
        const first = renderToStaticMarkup(React.createElement(PortSetup, { api, id: PORT_ID, notify: () => {} }));
        expect(first).toContain('Checking BO2Rust…');
        // What the first visit stored when port-status answered.
        const mock = new MockApi(0);
        mock.setPortScenario('ready');
        remember(api, portMemo(PORT_ID), { status: await mock.getPortStatus(PORT_ID), folders: await mock.getPortFolders(PORT_ID) }, api.dataGeneration());
        const revisit = renderToStaticMarkup(React.createElement(PortSetup, { api, id: PORT_ID, notify: () => {} }));
        expect(revisit).not.toContain('Checking BO2Rust…');
        expect(revisit).toContain('aria-label="Setup steps"');
    });
    it('after an action the remembered checklist is dropped, so the page never shows the pre-action state', async () => {
        const { api } = host({ port_stop: () => ({ stopped: true }) });
        remember(api, portMemo(PORT_ID), { status: {}, folders: {} }, api.dataGeneration());
        expect(recall(api, portMemo(PORT_ID))).toBeDefined();
        await api.stopPort(PORT_ID);
        expect(recall(api, portMemo(PORT_ID))).toBeUndefined();
        expect(renderToStaticMarkup(React.createElement(PortSetup, { api, id: PORT_ID, notify: () => {} }))).toContain('Checking BO2Rust…');
    });
    it('Discover renders the remembered catalog without a loading box', async () => {
        const { api } = host(replies(() => 'restored'));
        const loading = renderToStaticMarkup(React.createElement(Discover, { api, revision: 0, open: () => {} }));
        expect(loading).toContain('Loading…');
        remember(api, 'catalog', await api.listCatalog(), api.dataGeneration());
        const revisit = renderToStaticMarkup(React.createElement(Discover, { api, revision: 0, open: () => {} }));
        expect(revisit).not.toContain('Loading…');
        expect(revisit).toContain('SkyCraft');
    });
    it('a late pre-action catalog read cannot erase verified Home and Discover data', async () => {
        let state = 'restored';
        const table = replies(() => state);
        table.install = () => { state = 'deployed'; return { state: 'deployed' }; };
        const { api } = host(table);
        const stale = await api.listCatalog();
        const generation = api.dataGeneration();
        let finishOld!: () => void;
        const oldCompletion = new Promise<void>(resolve => { finishOld = resolve; })
            .then(() => remember(api, 'catalog', stale, generation));
        await drain(api.install('skycraft', { confirmed: true, expectPlan: digest, expectApprovals: approvalsDigest, approveDownload: false, approveNative: false }));
        const current = await api.listCatalog();
        expect(current[0]?.state).toBe('installed');
        remember(api, 'catalog', current, api.dataGeneration());
        finishOld(); await oldCompletion;

        const open = () => {};
        const home = renderToStaticMarkup(React.createElement(Home, { api, revision: 1, open, online: null, together: open, discover: open }));
        const discover = renderToStaticMarkup(React.createElement(Discover, { api, revision: 1, open }));
        expect(home).toContain('Jump back in');
        expect(discover).toContain('SkyCraft');
        expect(recall(api, 'catalog')).toEqual(current);
        expect(home + discover).not.toContain('Loading…');
    });
});
