import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { MockApi } from '../src/api/mock';
import { TauriApi } from '../src/api/tauri';
import { PORT_ID, PortTasks, portError } from '../src/api/ports';
import { PortBuildDialog, PortChecklist, PortPlayDialog, outputsKey, portOutcome, portReady, portSteps, type PortPhase, type PortProblem, type PortView } from '../src/components/PortSetup';
import type { PortScenario, PortStatus } from '../src/api/types';

// Contract fixtures: the exact JSON of the slice 1 CLI commands (p4-slice1-contract.md).
const rev = '26e88487dbca1979eca1ad046da839a07d8988ef';
const outputs = [
    { path: 'release/t6-session.exe', size: 1234567, sha256: 'a'.repeat(64) },
    { path: 'release/t6-client.exe', size: 7654321, sha256: 'b'.repeat(64) },
];
const cliStatus = (over: Partial<{ gameDir: string | null; missing: string[]; built: boolean; approved: boolean; profile: boolean; transform: boolean; bound: boolean; running: boolean }> = {}): PortStatus => ({
    package: 'bo2rust',
    content: { gameDir: over.gameDir === undefined ? 'D:\\Games\\Black Ops II' : over.gameDir, missing: over.missing ?? [] },
    runtime: { rev, built: over.built ?? true, approved: over.approved ?? true, outputs: over.built === false ? [] : outputs },
    assets: { profile: over.profile ?? true, transform: over.transform ?? true, bound: over.bound ?? true },
    session: { running: over.running ?? false, id: over.running ? 's-1' : null },
});
const cliPrepare = { package: 'bo2rust', rev, runtimeDir: 'C:\\Users\\you\\AppData\\Local\\nosblox\\ports\\bo2rust\\runtime\\' + rev, outputs, approved: true };
const cliLaunch = { package: 'bo2rust', sessionId: 's-1', server: '127.0.0.1:28960', clients: 2 };
const cliStop = { package: 'bo2rust', stopped: true, exits: [{ role: 'server', code: 0 }] };
const folders = { source: 'C:\\Users\\you\\Documents\\BO2Rust', gameDir: 'D:\\Games\\Black Ops II', assetsDir: 'C:\\Users\\you\\AppData\\Local\\nosblox\\ports\\bo2rust\\assets' };

const noop = () => {};
function render(view: PortView, options: { phase?: PortPhase; problem?: PortProblem | null; notice?: string; approved?: boolean } = {}): string {
    return renderToStaticMarkup(React.createElement(PortChecklist, {
        view, phase: options.phase ?? null, problem: options.problem ?? null, notice: options.notice ?? '', approved: options.approved ?? false,
        setApproved: noop, saveFolder: async () => {}, build: noop, approve: noop, check: noop, play: noop, stop: noop,
    }));
}
/** The button with exactly this label, and whether it is disabled. */
function button(html: string, label: string): { disabled: boolean } | null {
    const match = new RegExp(`<button([^>]*)>${label.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}</button>`).exec(html);
    return match ? { disabled: /\bdisabled=""/.test(match[1]!) } : null;
}
const ticks = (html: string) => (html.match(/ico ico-ok/g) ?? []).length;
async function mockView(scenario: PortScenario): Promise<PortView> {
    const api = new MockApi(0);
    api.setPortScenario(scenario);
    return { status: await api.getPortStatus(PORT_ID), folders: await api.getPortFolders(PORT_ID) };
}

afterEach(() => { vi.unstubAllGlobals(); });

describe('BO2Rust page: every state', () => {
    it('missing files: asks for the Black Ops 2 folder and keeps Play off', async () => {
        const html = render(await mockView('missing-files'));
        expect(html).toContain('Black Ops 2 files found');
        expect(html).toContain('Choose your Black Ops 2 folder.');
        expect(html).toContain('Black Ops 2 folder');
        expect(ticks(html)).toBe(0);
        expect(button(html, 'Play')).toEqual({ disabled: true });
        expect(html).toContain('Finish the steps above to play.');
        // Asks once for the BO2Rust folder; no Build until it is saved.
        expect(html).toContain('Choose your BO2Rust folder once.');
        expect(button(html, 'Build')).toBeNull();
        expect(html).toContain('After the build.');
    });
    it('missing files in a chosen folder: names each missing file and offers another folder', () => {
        const html = render({ status: cliStatus({ missing: ['zone/all/mp_raid.ff'] }), folders });
        expect(html).toContain('Missing in <code>D:\\Games\\Black Ops II</code>');
        expect(html).toContain('<code>zone/all/mp_raid.ff</code>');
        expect(html).toContain('value="D:\\Games\\Black Ops II"');
        expect(button(html, 'Play')).toEqual({ disabled: true });
    });
    it('not built: asks once for the BO2Rust folder, then builds from it', async () => {
        const first = render(await mockView('not-built'));
        expect(ticks(first)).toBe(1);
        expect(first).toContain('BO2Rust folder');
        expect(button(first, 'Build')).toBeNull();
        const html = render({ ...(await mockView('not-built')), folders });
        expect(html).toContain('From <code>C:\\Users\\you\\Documents\\BO2Rust</code>');
        expect(button(html, 'Build')).toEqual({ disabled: false });
    });
    it('building: says it takes long, and nothing else can start', async () => {
        const view = await mockView('not-built');
        const html = render(view, { phase: 'building' });
        expect(html).toContain('Building… This can take many minutes. You can keep using nosblox.');
        expect(button(html, 'Build')).toBeNull();
        expect(button(html, 'Check again')).toEqual({ disabled: true });
        expect(button(html, 'Play')).toEqual({ disabled: true });
    });
    it('approval needed: shows every file name, size and SHA-256, and approves only after the box is ticked', async () => {
        const view = await mockView('approval');
        const html = render(view, { notice: portOutcome('building', 'NATIVE_APPROVAL_REQUIRED: approve these outputs (CLI exit 1)').notice });
        for (const file of view.status.runtime.outputs) {
            expect(html).toContain(`<b>${file.path}</b> · ${file.size.toLocaleString('en-US')} bytes`);
            expect(html).toContain(`<code>${file.sha256}</code>`);
        }
        expect(html).toContain('18,432,512 bytes');
        expect(html).toContain('I approve running these exact files');
        expect(html).toContain('Approval is your consent, not a safety check.');
        expect(html).toContain('Build finished. Check the files, then approve them.');
        expect(html).not.toContain('role="alert"');
        expect(button(html, 'Approve')).toEqual({ disabled: true });
        expect(button(render(view, { approved: true }), 'Approve')).toEqual({ disabled: false });
        expect(button(html, 'Play')).toEqual({ disabled: true });
    });
    it('assets missing: says where to copy profile.json and transform.json', async () => {
        const view = await mockView('assets-missing');
        const html = render(view);
        expect(ticks(html)).toBe(3);
        expect(html).toContain(view.folders.assetsDir);
        expect(html).toContain('Missing: profile.json and transform.json');
        expect(button(html, 'Check again')).toEqual({ disabled: false });
        const one = render({ status: cliStatus({ transform: false, bound: false }), folders });
        expect(one).toContain('Missing: transform.json');
        const unbound = render({ status: cliStatus({ bound: false }), folders });
        expect(unbound).toContain('These two files do not belong together. Copy the matching pair.');
        expect(button(unbound, 'Play')).toEqual({ disabled: true });
    });
    it('ready: four checks done and Play is on', async () => {
        const view = await mockView('ready');
        const html = render(view);
        expect(portReady(view)).toBe(true);
        expect(ticks(html)).toBe(4);
        expect(button(html, 'Play')).toEqual({ disabled: false });
        expect(html).not.toContain('Finish the steps above');
        expect(html).toContain('BO2Rust <code>26e88487</code> is built.');
        expect(button(render(view, { phase: 'starting' }), 'Starting…')).toEqual({ disabled: true });
    });
    it('running: Stop instead of Play', async () => {
        const html = render(await mockView('running'));
        expect(html).toContain('<b>Running:</b> 1 server and 2 game windows.');
        expect(button(html, 'Stop')).toEqual({ disabled: false });
        expect(button(html, 'Play')).toBeNull();
        expect(button(render(await mockView('running'), { phase: 'stopping' }), 'Stopping…')).toEqual({ disabled: true });
    });
    it('error: shows the CLI message as plain text', async () => {
        const failure = 'SERVER_NOT_READY: the server did not say it was ready within 60 seconds. Its log is in the session folder (CLI exit 1)';
        const outcome = portOutcome('starting', failure);
        const html = render(await mockView('error'), { problem: outcome.problem });
        expect(html).toContain('<div class="notice error" role="alert"><p>The server did not say it was ready within 60 seconds. Its log is in the session folder</p></div>');
        expect(html).not.toContain('CLI exit');
        expect(html).not.toContain('SERVER_NOT_READY');
    });
    it('confirm dialogs say exactly what happens', async () => {
        const play = renderToStaticMarkup(React.createElement(PortPlayDialog, { confirm: noop, cancel: noop }));
        expect(play).toContain('Play BO2Rust?');
        expect(play).toContain('Starts 1 server and 2 game windows on this PC.');
        const build = renderToStaticMarkup(React.createElement(PortBuildDialog, { view: await mockView('not-built'), confirm: noop, cancel: noop }));
        expect(build).toContain('This runs BO2Rust’s build code on this PC. It can take many minutes.');
        expect(build).toContain('<code>26e88487</code>');
    });
});

describe('BO2Rust page rules', () => {
    it('derives each step from port-status alone', () => {
        expect(portSteps({ status: cliStatus(), folders }).map(s => s.done)).toEqual([true, true, true, true]);
        expect(portSteps({ status: cliStatus({ gameDir: null }), folders }).map(s => s.done)).toEqual([false, true, true, true]);
        // Approval without a build never counts.
        expect(portSteps({ status: cliStatus({ built: false, approved: true }), folders }).map(s => s.done)).toEqual([true, false, false, true]);
        expect(portReady({ status: cliStatus({ bound: false }), folders })).toBe(false);
    });
    it('a ticked approval belongs to exactly the files shown', () => {
        expect(outputsKey(outputs)).not.toBe(outputsKey([{ ...outputs[0]!, sha256: 'c'.repeat(64) }, outputs[1]!]));
        expect(outputsKey([])).toBe('');
    });
    it('splits host errors into code and plain text', () => {
        expect(portError(new Error('GAME_MISSING: choose the Black Ops 2 folder (CLI exit 1)'))).toEqual({ code: 'GAME_MISSING', text: 'Choose the Black Ops 2 folder' });
        expect(portError('PATH_REQUIRED: use the full path')).toEqual({ code: 'PATH_REQUIRED', text: 'Use the full path' });
        expect(portError(new Error('Tauri IPC is unavailable.'))).toEqual({ code: null, text: 'Tauri IPC is unavailable.' });
        expect(portError(undefined).text).toMatch(/Try again/);
    });
    it('only a build that needs approval turns into the approval step', () => {
        expect(portOutcome('building', 'NATIVE_APPROVAL_REQUIRED: x').problem).toBeNull();
        expect(portOutcome('approving', 'NATIVE_APPROVAL_REQUIRED: x').problem?.code).toBe('NATIVE_APPROVAL_REQUIRED');
        expect(portOutcome('building', 'BUILD_FAILED: cargo exited 101').problem).toEqual({ code: 'BUILD_FAILED', text: 'Cargo exited 101' });
        expect(portOutcome('stopping', null)).toEqual({ notice: 'Stopped.', problem: null });
    });
    it('keeps long actions while the page is closed and lets Stop through', async () => {
        const tasks = new PortTasks();
        let finish!: () => void;
        const build = tasks.run('bo2rust', 'building', () => new Promise<void>(resolve => { finish = resolve; }));
        expect(tasks.current('bo2rust')).toMatchObject({ kind: 'building', running: true });
        await expect(tasks.run('bo2rust', 'starting', async () => 1)).rejects.toThrow('PORT_BUSY');
        tasks.clear('bo2rust');
        expect(tasks.current('bo2rust')?.running).toBe(true);
        finish();
        await build;
        await tasks.current('bo2rust')?.done;
        expect(tasks.current('bo2rust')).toBeNull();
        await expect(tasks.run('bo2rust', 'approving', async () => { throw new Error('APPROVAL_CHANGED: x'); })).rejects.toThrow('APPROVAL_CHANGED');
        expect(tasks.current('bo2rust')).toMatchObject({ kind: 'approving', running: false, error: 'APPROVAL_CHANGED: x' });
        tasks.clear('bo2rust');
        expect(tasks.current('bo2rust')).toBeNull();
    });
});

describe('MockApi: BO2Rust for the browser dev server', () => {
    it('walks from missing files to running and back', async () => {
        const api = new MockApi(0);
        api.setPortScenario('missing-files');
        await expect(api.setPortFolder(PORT_ID, 'gameDir', 'Games\\BO2')).rejects.toThrow('PATH_REQUIRED');
        await expect(api.setPortFolder(PORT_ID, 'gameDir', 'C:\\Games\\..\\Windows')).rejects.toThrow('PATH_REQUIRED');
        await api.setPortFolder(PORT_ID, 'gameDir', ' D:\\Games\\Black Ops II ');
        expect((await api.getPortStatus(PORT_ID)).content).toEqual({ gameDir: 'D:\\Games\\Black Ops II', missing: [] });
        await expect(api.preparePort(PORT_ID, { confirmed: true })).rejects.toThrow('SOURCE_REQUIRED');
        await api.setPortFolder(PORT_ID, 'source', 'C:\\Users\\you\\Documents\\BO2Rust');
        await expect(api.preparePort(PORT_ID, { confirmed: false })).rejects.toThrow('CONFIRMATION_REQUIRED');
        await expect(api.preparePort(PORT_ID, { confirmed: true })).rejects.toThrow('NATIVE_APPROVAL_REQUIRED');
        const built = await api.getPortStatus(PORT_ID);
        expect(built.runtime).toMatchObject({ built: true, approved: false });
        await expect(api.preparePort(PORT_ID, { confirmed: true, approve: [{ ...built.runtime.outputs[0]!, sha256: 'f'.repeat(64) }, built.runtime.outputs[1]!] })).rejects.toThrow('APPROVAL_CHANGED');
        expect((await api.preparePort(PORT_ID, { confirmed: true, approve: built.runtime.outputs })).approved).toBe(true);
        await expect(api.launchPort(PORT_ID, { confirmed: true })).rejects.toThrow('ASSETS_MISSING');
        // Simulated hand copy: the page's first read after approval still finds nothing; Check again finds both.
        expect((await api.getPortStatus(PORT_ID)).assets.profile).toBe(false);
        expect((await api.getPortStatus(PORT_ID)).assets).toEqual({ profile: true, transform: true, bound: true });
        await expect(api.launchPort(PORT_ID, { confirmed: false })).rejects.toThrow('CONFIRMATION_REQUIRED');
        expect(await api.launchPort(PORT_ID, { confirmed: true })).toEqual({ package: 'bo2rust', sessionId: 'example-session-1', server: '127.0.0.1:28960', clients: 2 });
        expect((await api.getPortStatus(PORT_ID)).session.running).toBe(true);
        expect((await api.stopPort(PORT_ID)).stopped).toBe(true);
        expect((await api.getPortStatus(PORT_ID)).session).toEqual({ running: false, id: null });
    });
    it('offers a running build and a failing Play', async () => {
        const api = new MockApi(0);
        api.setPortScenario('building');
        const task = api.portTask(PORT_ID);
        expect(task).toMatchObject({ kind: 'building', running: true });
        await expect(api.launchPort(PORT_ID, { confirmed: true })).rejects.toThrow('PORT_BUSY');
        await task!.done;
        expect(api.portTask(PORT_ID)?.error).toMatch(/^NATIVE_APPROVAL_REQUIRED/);
        api.setPortScenario('error');
        await expect(api.launchPort(PORT_ID, { confirmed: true })).rejects.toThrow('SERVER_NOT_READY');
    });
    it('refuses every other package and resets with the global scenario', async () => {
        const api = new MockApi(0);
        await expect(api.getPortStatus('skycraft')).rejects.toThrow('UNSUPPORTED_PACKAGE');
        await expect(api.preparePort('skycraft', { confirmed: true })).rejects.toThrow('UNSUPPORTED_PACKAGE');
        api.setPortScenario('ready');
        api.setScenario('fresh', 'normal');
        expect((await api.getPortStatus(PORT_ID)).content.gameDir).toBeNull();
    });
});

describe('TauriApi: BO2Rust commands', () => {
    function host(answers: Record<string, unknown>) {
        const invoke = vi.fn(async (command: string) => {
            const answer = answers[command];
            if (answer instanceof Error) throw answer.message;
            return answer;
        });
        vi.stubGlobal('window', { __TAURI__: { core: { invoke, Channel: class {} } } });
        return { api: new TauriApi(), invoke };
    }
    it('sends only the package id, the folder kind and path, and explicit consent', async () => {
        const { api, invoke } = host({ port_status: cliStatus(), port_folders_get: folders, port_folder_set: folders, port_prepare: cliPrepare, port_launch: cliLaunch, port_stop: cliStop });
        expect(await api.getPortStatus('bo2rust')).toEqual(cliStatus());
        expect(await api.getPortFolders('bo2rust')).toEqual(folders);
        await api.setPortFolder('bo2rust', 'gameDir', '  D:\\Games\\Black Ops II  ');
        await expect(api.preparePort('bo2rust', { confirmed: false })).rejects.toThrow('CONFIRMATION_REQUIRED');
        await expect(api.launchPort('bo2rust', { confirmed: false })).rejects.toThrow('CONFIRMATION_REQUIRED');
        expect(await api.preparePort('bo2rust', { confirmed: true })).toEqual(cliPrepare);
        await api.preparePort('bo2rust', { confirmed: true, approve: outputs });
        expect(await api.launchPort('bo2rust', { confirmed: true })).toEqual(cliLaunch);
        expect(await api.stopPort('bo2rust')).toEqual(cliStop);
        expect(invoke.mock.calls).toEqual([
            ['port_status', { package: 'bo2rust' }],
            ['port_folders_get', { package: 'bo2rust' }],
            ['port_folder_set', { package: 'bo2rust', kind: 'gameDir', path: 'D:\\Games\\Black Ops II' }],
            ['port_prepare', { package: 'bo2rust', confirmed: true, approveNative: false }],
            ['port_prepare', { package: 'bo2rust', confirmed: true, approveNative: true, approved: [['release/t6-session.exe', 1234567, 'a'.repeat(64)], ['release/t6-client.exe', 7654321, 'b'.repeat(64)]] }],
            ['port_launch', { package: 'bo2rust', confirmed: true }],
            ['port_stop', { package: 'bo2rust' }],
        ]);
    });
    it('keeps CLI errors verbatim and remembers a failed build for the page', async () => {
        const { api } = host({ port_prepare: new Error('NATIVE_APPROVAL_REQUIRED: approve these outputs (CLI exit 1)'), port_status: new Error('CLI_TIMEOUT: this step took longer than 2 minutes, so nosblox stopped it') });
        await expect(api.preparePort('bo2rust', { confirmed: true })).rejects.toThrow('NATIVE_APPROVAL_REQUIRED: approve these outputs (CLI exit 1)');
        expect(api.portTask('bo2rust')).toMatchObject({ kind: 'building', running: false, error: 'NATIVE_APPROVAL_REQUIRED: approve these outputs (CLI exit 1)' });
        api.clearPortTask('bo2rust');
        expect(api.portTask('bo2rust')).toBeNull();
        await expect(api.getPortStatus('bo2rust')).rejects.toThrow('CLI_TIMEOUT');
    });
    it('lists BO2Rust from the catalog without the SkyCraft-only package command', async () => {
        const manifest = { id: 'bo2rust', version: '0.1.0', creator: 'Emma / MarniBands (local source project)', repo: 'https://github.com/MarniBands/BO2Rust.git', license: 'Private local-only use', runtimeDownloads: false, artifacts: [], passthrough: null, provenance: [{ checked_on: '2026-10-05' }, { checked_on: '2026-10-17' }] };
        const { api, invoke } = host({ catalog_list: [manifest, { ...manifest, id: 'hl2rs' }] });
        const pkg = await api.getPackage('bo2rust');
        expect(invoke.mock.calls).toEqual([['catalog_list', undefined]]);
        expect(pkg).toMatchObject({ id: 'bo2rust', kind: 'port', title: 'BO2Rust', repo: 'BO2Rust', games: ['bo2'], example: false, addedAt: '2026-10-17', components: [] });
        const catalog = await api.listCatalog();
        expect(catalog.map(p => p.id)).toEqual(['bo2rust']);
    });
});
