import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TauriApi } from '../src/api/tauri';
import { MockApi } from '../src/api/mock';
import { ComponentFileError, ComponentWatch, componentError, dropPaths, importDropped, MAX_DROPPED, SCAN_INTERVAL_MS, SCAN_LIMIT_MS } from '../src/api/components';
import { ComponentRequirement, ComponentSetupExtras, type ComponentSetup } from '../src/components/ComponentSetup';
import { PlanDetails } from '../src/components/setup/ConsentScreen';
import { consentView } from '../src/components/setup/consent';
import type { Component, ComponentScan, InstallPlan } from '../src/api/types';

class Channel { onmessage: (event: unknown) => void = () => {}; }
type Handler = (event: { payload: unknown }) => void;
/** Fake host: window.__TAURI__.core.invoke plus the global event API used for window drops. */
function host(handler: (command: string, args?: Record<string, unknown>) => unknown = () => ({})) {
    const invoke = vi.fn(async (command: string, args?: Record<string, unknown>) => handler(command, args));
    const listeners = new Map<string, Handler>();
    const unlisten = vi.fn();
    const listen = vi.fn(async (name: string, callback: Handler) => {
        listeners.set(name, callback);
        return () => { listeners.delete(name); unlisten(name); };
    });
    vi.stubGlobal('window', { __TAURI__: { core: { invoke, Channel }, event: { listen } } });
    return { api: new TauriApi(), invoke, listen, listeners, unlisten };
}
const guide = { file_label: 'Skyrim Script Extender (SKSE64) Steam', section: 'Main files', steps: ['Open the Files tab.'], avoid: ['Not the GOG version: your Skyrim is the Steam version.'] };
const listing = (overrides: Record<string, unknown> = {}) => ({ components: [
    { id: 'skse64', version: '2.3.1', instructions: ['cli steps'], cached: false, verified: false, satisfied_in_place: false, guide, in_place: { total: 3, matching: 1, different: 1, missing: 1, note: '2 of 3 SKSE files are already in this Skyrim folder.' }, ...overrides },
    { id: 'address-library', version: '13', cached: true, verified: true, satisfied_in_place: false, guide: { ...guide, file_label: 'Address Library All in One (1.7.104.0) v13' }, in_place: null },
] });
const cliScan = {
    components: [
        { id: 'skse64', cached: false, satisfied_in_place: false, found: null, imported: false, import_error: null },
        { id: 'address-library', cached: true, satisfied_in_place: false, found: { path: 'C:\\Users\\you\\AppData\\Roaming\\Vortex\\downloads\\skyrimse\\al.zip', source: 'vortex' }, imported: true, import_error: null },
    ],
    diagnoses: [{ path: 'C:\\Users\\you\\Downloads\\skse64_gog.7z', component: 'skse64', code: 'GOG_BUILD', message: 'This is the GOG version of SKSE.' }],
    searched: [{ source: 'downloads', path: 'C:\\Users\\you\\Downloads', exists: true }, { source: 'mo2', path: 'C:\\Users\\you\\AppData\\Local\\ModOrganizer', exists: false }, { source: 'other', path: 'X:\\', exists: true }],
};
afterEach(() => { vi.unstubAllGlobals(); vi.useRealTimers(); });

describe('TauriApi: component data from the CLI contract', () => {
    it('maps guide, cache, in-place state and a plain note for partly present files', async () => {
        const { api, invoke } = host(command => command === 'components_list' ? listing() : { component: 'skse64', cached: true });
        const skse = await api.importComponentFile('C:\\Downloads\\skse.7z');
        expect(invoke.mock.calls.map(c => c[0])).toEqual(['component_import_any', 'components_list']);
        expect(skse).toEqual({ id: 'skse64', title: 'SKSE 2.3.1', name: 'SKSE', instructions: 'cli steps', verified: false, cached: false, satisfiedInPlace: false,
            guide: { fileLabel: 'Skyrim Script Extender (SKSE64) Steam', section: 'Main files', steps: ['Open the Files tab.'], avoid: ['Not the GOG version: your Skyrim is the Steam version.'] },
            presentNote: '2 of 3 SKSE files are already in this Skyrim folder.' });
    });
    it('treats a component already installed in the game folder as satisfied without a note', async () => {
        host(command => command === 'components_list' ? listing({ satisfied_in_place: true, in_place: { total: 3, matching: 3, different: 0, missing: 0, note: 'all match' } }) : { component: 'skse64' });
        const skse = await new TauriApi().importComponentFile('C:\\Downloads\\skse.7z', 'skse64');
        expect(skse).toMatchObject({ verified: true, cached: false, satisfiedInPlace: true });
        expect(skse.presentNote).toBeUndefined();
    });
    it('still reads the older verified field as cached', async () => {
        host(command => command === 'components_list' ? { components: [{ id: 'skse64', version: '2.3.1', instructions: [], verified: true }] } : { component: 'skse64' });
        expect(await new TauriApi().importComponentFile('C:\\Downloads\\skse.7z')).toMatchObject({ verified: true, cached: true, satisfiedInPlace: false });
    });
    it('scans with import and maps found files, wrong files and searched folders', async () => {
        const { api, invoke } = host(() => cliScan);
        const scan = await api.scanComponents({ import: true });
        expect(invoke.mock.calls[0]).toEqual(['components_scan', { import: true, dirs: [] }]);
        expect(scan.components).toEqual([
            { id: 'skse64', cached: false, satisfiedInPlace: false, found: null },
            { id: 'address-library', cached: true, satisfiedInPlace: false, found: { path: cliScan.components[1]!.found!.path, source: 'vortex' } },
        ]);
        expect(scan.diagnoses).toEqual([cliScan.diagnoses[0]]);
        expect(scan.searched.map(s => s.source)).toEqual(['downloads', 'mo2']);
        await api.scanComponents();
        await api.scanComponents({ dirs: ['  D:\\MO2\\downloads  ', ''] });
        expect(invoke.mock.calls[1]?.[1]).toEqual({ import: false, dirs: [] });
        expect(invoke.mock.calls[2]?.[1]).toEqual({ import: false, dirs: ['D:\\MO2\\downloads'] });
    });
    it('explains a verified match that could not be cached', async () => {
        const failed = { ...cliScan, diagnoses: [], components: [{ ...cliScan.components[1]!, cached: false, imported: false, import_error: 'BUSY: Another nosblox operation owns this data directory' }] };
        const scan = await host(() => failed).api.scanComponents({ import: true });
        expect(scan.diagnoses).toEqual([{ path: failed.components[0]!.found!.path, component: 'address-library', code: 'BUSY', message: 'nosblox is busy with another task. Try again in a moment.' }]);
    });
    it('imports by hash without an id, or for a chosen component, through one host command', async () => {
        const { api, invoke } = host(command => command === 'components_list' ? listing() : { component: 'address-library', cached: true, source_path: 'x' });
        expect((await api.importComponentFile('  C:\\Downloads\\Address Library (1).zip ')).id).toBe('address-library');
        await api.importComponentFile('C:\\Downloads\\al.zip', 'address-library');
        expect(invoke.mock.calls[0]).toEqual(['component_import_any', { path: 'C:\\Downloads\\Address Library (1).zip' }]);
        expect(invoke.mock.calls[2]).toEqual(['component_import_any', { path: 'C:\\Downloads\\al.zip', component: 'address-library' }]);
        await expect(api.importComponentFile('   ')).rejects.toMatchObject({ code: 'PATH_REQUIRED' });
        expect(invoke).toHaveBeenCalledTimes(4);
    });
    it('turns CLI refusals into stable codes with the CLI’s plain explanation', async () => {
        const { api } = host(() => { throw 'WRONG_FILE: This is Address Library, not SKSE. Choose "Skyrim Script Extender (SKSE64) Steam" instead. (CLI exit 1)'; });
        const error = await api.importComponentFile('C:\\Downloads\\al.zip', 'skse64').catch(e => e);
        expect(error).toBeInstanceOf(ComponentFileError);
        expect(error).toMatchObject({ code: 'WRONG_FILE', message: 'This is Address Library, not SKSE. Choose "Skyrim Script Extender (SKSE64) Steam" instead.' });
    });
    it('opens a component page by id only; no address leaves the window', async () => {
        const { api, invoke } = host(() => null);
        await api.openComponentPage('skse64');
        expect(invoke.mock.calls).toEqual([['component_open_page', { component: 'skse64' }]]);
        expect(JSON.stringify(invoke.mock.calls)).not.toMatch(/https?:|nexusmods/i);
    });
    it('runs scans and imports one at a time because the CLI holds one lock', async () => {
        let release: () => void = () => {};
        const order: string[] = [];
        const { api } = host(async command => {
            order.push(`start ${command}`);
            if (command === 'components_scan') await new Promise<void>(resolve => { release = resolve; });
            order.push(`end ${command}`);
            return command === 'components_scan' ? cliScan : command === 'components_list' ? listing() : { component: 'skse64' };
        });
        const scanning = api.scanComponents({ import: true });
        const importing = api.importComponentFile('C:\\Downloads\\skse.7z');
        await new Promise(resolve => setTimeout(resolve, 0));
        expect(order).toEqual(['start components_scan']);
        release();
        await Promise.all([scanning, importing]);
        expect(order).toEqual(['start components_scan', 'end components_scan', 'start component_import_any', 'end component_import_any', 'start components_list', 'end components_list']);
    });
    it('maps kept-in-place files, component notes and changed kept files', async () => {
        const { api } = host(() => ({ package: 'skycraft', digest: 'a'.repeat(64), game_root: 'C:\\Game', adds: [], overwrites: [], created_directories: [], external_state: [], missing_components: [], required_approvals: { download: [], native: [] },
            components: [{ id: 'skse64', title: 'SKSE', satisfied_in_place: true, note: 'SKSE is already installed in this Skyrim folder.' }], kept_in_place: ['skse64_loader.exe'] }));
        expect(await api.planInstall('skycraft')).toMatchObject({ keptInPlace: ['skse64_loader.exe'], componentNotes: [{ id: 'skse64', title: 'SKSE', satisfiedInPlace: true, note: 'SKSE is already installed in this Skyrim folder.' }] });
    });
});

describe('TauriApi: window drag and drop', () => {
    it('listens to the drag events, reports hover and passes dropped paths', async () => {
        const { api, listen, listeners, unlisten } = host();
        const hover = vi.fn();
        const drop = vi.fn();
        const stop = await api.onFileDrop({ hover, drop });
        expect(listen.mock.calls.map(c => c[0])).toEqual(['tauri://drag-enter', 'tauri://drag-leave', 'tauri://drag-drop']);
        listeners.get('tauri://drag-enter')!({ payload: { paths: ['C:\\a.7z'], position: { x: 1, y: 2 } } });
        expect(hover).toHaveBeenLastCalledWith(true);
        listeners.get('tauri://drag-drop')!({ payload: { paths: ['C:\\a.7z', 'C:\\a.7z', 7, '', 'D:\\b.zip'], position: { x: 1, y: 2 } } });
        expect(hover).toHaveBeenLastCalledWith(false);
        expect(drop).toHaveBeenCalledWith(['C:\\a.7z', 'D:\\b.zip']);
        listeners.get('tauri://drag-drop')!({ payload: { position: { x: 0, y: 0 } } });
        listeners.get('tauri://drag-drop')!({ payload: null });
        expect(drop).toHaveBeenCalledTimes(1);
        stop();
        expect(unlisten).toHaveBeenCalledTimes(3);
        expect(listeners.size).toBe(0);
    });
    it('releases earlier listeners when a later one fails, and needs no event API to load', async () => {
        const { api, listen, unlisten } = host();
        listen.mockImplementationOnce(async () => () => { unlisten('enter'); }).mockRejectedValueOnce(new Error('denied'));
        await expect(api.onFileDrop({ hover: () => {}, drop: () => {} })).rejects.toThrow('denied');
        expect(unlisten).toHaveBeenCalledWith('enter');
        vi.stubGlobal('window', { __TAURI__: { core: {} } });
        const stop = await new TauriApi().onFileDrop({ hover: () => {}, drop: () => {} });
        expect(() => stop()).not.toThrow();
    });
    it('limits and cleans drop payloads', () => {
        expect(dropPaths({ paths: Array.from({ length: 20 }, (_, i) => `C:\\f${i}.7z`) })).toHaveLength(MAX_DROPPED);
        expect(dropPaths('C:\\a.7z')).toEqual([]);
        expect(dropPaths({ paths: 'C:\\a.7z' })).toEqual([]);
    });
});

describe('dropped files', () => {
    const component = (id: string): Component => ({ id, title: id, instructions: '', verified: true, cached: true });
    it('checks files one at a time, de-duplicated and bounded, and searches a dropped folder', async () => {
        let active = 0;
        const seen: string[] = [];
        const api = {
            importComponentFile: vi.fn(async (path: string) => {
                expect(++active).toBe(1);
                seen.push(path);
                await new Promise(resolve => setTimeout(resolve, 1));
                active--;
                if (path.endsWith('folder')) throw 'FOLDER_DROPPED: that is a folder (CLI exit 1)';
                if (path.endsWith('.exe')) throw new ComponentFileError('NOT_AN_ARCHIVE', 'This isn\'t a .7z or .zip archive.');
                return component('skse64');
            }),
            scanComponents: vi.fn(async (): Promise<ComponentScan> => ({ components: [], diagnoses: [], searched: [] })),
        };
        const outcomes = await importDropped(api, ['C:\\skse.7z', 'C:\\skse.7z', 'C:\\folder', 'C:\\setup.exe', ...Array.from({ length: 10 }, (_, i) => `C:\\x${i}.zip`)]);
        expect(outcomes).toHaveLength(MAX_DROPPED);
        expect(seen.slice(0, 3)).toEqual(['C:\\skse.7z', 'C:\\folder', 'C:\\setup.exe']);
        expect(outcomes[0]).toMatchObject({ path: 'C:\\skse.7z', component: { id: 'skse64' } });
        expect(outcomes[1]).toMatchObject({ path: 'C:\\folder', scan: { components: [] } });
        expect(api.scanComponents).toHaveBeenCalledWith({ import: true, dirs: ['C:\\folder'] });
        expect(outcomes[2]?.error).toMatchObject({ code: 'NOT_AN_ARCHIVE' });
    });
});

describe('refusal wording', () => {
    it.each([
        ['GOG_BUILD: This is the GOG version of SKSE. Your Skyrim is the Steam version. (CLI exit 1)', 'GOG_BUILD', 'This is the GOG version of SKSE. Your Skyrim is the Steam version.'],
        ['INCOMPLETE_DOWNLOAD: This download hasn\'t finished yet. (CLI exit 1)', 'INCOMPLETE_DOWNLOAD', 'This download hasn\'t finished yet.'],
        ['SPECIAL_EDITION_1_5_97: This SKSE is for Skyrim Special Edition 1.5.97. (CLI exit 1)', 'SPECIAL_EDITION_1_5_97', 'This SKSE is for Skyrim Special Edition 1.5.97.'],
        ['UNSUPPORTED_RUNTIME: This Address Library is for Skyrim 1.6.1170, not your Skyrim 1.7.104. (CLI exit 1)', 'UNSUPPORTED_RUNTIME', 'This Address Library is for Skyrim 1.6.1170, not your Skyrim 1.7.104.'],
        ['NOT_AN_ARCHIVE: (CLI exit 1)', 'NOT_AN_ARCHIVE', 'This is not a .7z or .zip archive. Download the archive itself, not an installer or a web page.'],
        ['PATH_REQUIRED: use the full path of the file on this PC', 'PATH_REQUIRED', 'Use the full path of the file on this PC, starting with a drive letter such as C:\\. Network shares are not accepted.'],
        ['BUSY: Another nosblox operation owns this data directory: locked (CLI exit 1)', 'BUSY', 'nosblox is busy with another task. Try again in a moment.'],
        ['UNRESOLVED_PIN: establish the first pin (CLI exit 1)', 'UNRESOLVED_PIN', 'UNRESOLVED_PIN: establish the first pin'],
        ['{"code":"WRONG_FILE","message":"raw","diagnosis":"Plain words."} (CLI exit 1)', 'WRONG_FILE', 'Plain words.'],
        ['WRONG_VERSION: This is SKSE 2.2.6.\ndiagnosis: Choose 2.3.1 instead. (CLI exit 1)', 'WRONG_VERSION', 'Choose 2.3.1 instead.'],
        ['CLI_START: missing binary', 'CLI_START', 'CLI_START: missing binary'],
    ])('%s', (raw, code, message) => {
        expect(componentError(raw)).toMatchObject({ code, message });
        expect(componentError(new Error(raw))).toMatchObject({ code, message });
    });
});

describe('download-folder watch', () => {
    const scan = (done: boolean): ComponentScan => ({ components: [{ id: 'skse64', cached: done, satisfiedInPlace: false, found: null }], diagnoses: [], searched: [] });
    const watcher = (results: (() => Promise<ComponentScan>)[]) => {
        const calls = { scans: 0, ends: [] as string[], errors: 0, results: [] as ComponentScan[] };
        const watch = new ComponentWatch({
            scan: () => { const next = results[Math.min(calls.scans, results.length - 1)]!; calls.scans++; return next(); },
            onScan: s => calls.results.push(s), onError: () => calls.errors++, onEnd: reason => calls.ends.push(reason),
        });
        return { watch, calls };
    };
    it('scans at once, then 3 s after each scan finishes, and stops when satisfied', async () => {
        vi.useFakeTimers();
        const { watch, calls } = watcher([async () => scan(false), async () => scan(false), async () => scan(true)]);
        watch.start();
        await vi.advanceTimersByTimeAsync(0);
        expect(calls.scans).toBe(1);
        await vi.advanceTimersByTimeAsync(SCAN_INTERVAL_MS - 1);
        expect(calls.scans).toBe(1);
        await vi.advanceTimersByTimeAsync(1);
        expect(calls.scans).toBe(2);
        await vi.advanceTimersByTimeAsync(SCAN_INTERVAL_MS);
        expect(calls).toMatchObject({ scans: 3, ends: ['satisfied'] });
        expect(watch.running).toBe(false);
        await vi.advanceTimersByTimeAsync(SCAN_INTERVAL_MS * 5);
        expect(calls.scans).toBe(3);
    });
    it('never overlaps a slow scan', async () => {
        vi.useFakeTimers();
        const { watch, calls } = watcher([() => new Promise(resolve => setTimeout(() => resolve(scan(false)), 10_000))]);
        watch.start();
        await vi.advanceTimersByTimeAsync(9_999);
        expect(calls.scans).toBe(1);
        await vi.advanceTimersByTimeAsync(1 + SCAN_INTERVAL_MS);
        expect(calls.scans).toBe(2);
        watch.stop();
    });
    it('gives up after 15 minutes so the screen can offer Check again', async () => {
        vi.useFakeTimers();
        const { watch, calls } = watcher([async () => scan(false)]);
        watch.start();
        await vi.advanceTimersByTimeAsync(SCAN_LIMIT_MS + SCAN_INTERVAL_MS);
        expect(calls.ends).toEqual(['timeout']);
        expect(calls.scans).toBe(SCAN_LIMIT_MS / SCAN_INTERVAL_MS + 1);
        const before = calls.scans;
        await vi.advanceTimersByTimeAsync(SCAN_LIMIT_MS);
        expect(calls.scans).toBe(before);
        watch.start();
        await vi.advanceTimersByTimeAsync(0);
        expect(calls.scans).toBe(before + 1);
        watch.stop();
    });
    it('drops a result that arrives after stop, as when leaving the screen', async () => {
        vi.useFakeTimers();
        let finish: (s: ComponentScan) => void = () => {};
        const { watch, calls } = watcher([() => new Promise(resolve => { finish = resolve; })]);
        watch.start();
        watch.stop();
        finish(scan(true));
        await vi.advanceTimersByTimeAsync(SCAN_INTERVAL_MS * 3);
        expect(calls).toMatchObject({ scans: 1, results: [], ends: [] });
    });
    it('stops after three failures in a row; a success resets the count', async () => {
        vi.useFakeTimers();
        const fail = async (): Promise<ComponentScan> => { throw new Error('BUSY'); };
        const { watch, calls } = watcher([fail, fail, async () => scan(false), fail, fail, fail]);
        watch.start();
        await vi.advanceTimersByTimeAsync(SCAN_INTERVAL_MS * 10);
        expect(calls).toMatchObject({ scans: 6, errors: 5, ends: ['failed'] });
    });
});

const missing: Component = { id: 'skse64', title: 'SKSE 2.3.1', name: 'SKSE', instructions: 'cli steps', verified: false, cached: false, satisfiedInPlace: false,
    guide: { fileLabel: 'Skyrim Script Extender (SKSE64) Steam', section: 'Main files', steps: ['Open the Files tab.', 'Click Manual download.'], avoid: ['Not the GOG version.', 'Not SKSE VR.'] } };
const row = (props: Partial<Parameters<typeof ComponentRequirement>[0]> = {}) => renderToStaticMarkup(React.createElement(ComponentRequirement, { component: missing, diagnoses: [], watch: 'idle', opened: false, disabled: false, onGet: () => {}, ...props }));
describe('guidance and status rendering', () => {
    it('shows the Get button, the exact file to click, its section, steps and what to avoid', () => {
        const html = row();
        for (const text of ['>Get SKSE</button>', 'Skyrim Script Extender (SKSE64) Steam', 'File to download · Main files', 'Open the Files tab.', 'Click Manual download.', 'Avoid:', 'Not the GOG version.', 'Not SKSE VR.', 'Needed before you can play.'])
            expect(html, text).toContain(text);
        expect(html).toContain('aria-hidden="true">!</span>');
        expect(html).not.toMatch(/https?:|<img|nexus.?logo/i);
        expect(html).not.toContain('cli steps');
    });
    it('shows watching, opened and wrong-file states inline', () => {
        expect(row({ watch: 'watching' })).toContain('Not found yet. nosblox is watching your download folders.');
        expect(row({ opened: true })).toContain('The page is open in your browser.');
        const html = row({ diagnoses: [{ path: 'C:\\Users\\you\\Downloads\\skse64_2_00_20_gog.7z', component: 'skse64', code: 'GOG_BUILD', message: 'This is the GOG version of SKSE.' }] });
        expect(html).toContain('<b>skse64_2_00_20_gog.7z</b>: This is the GOG version of SKSE.');
        expect(html).toContain('it is not the right one');
        expect(html).toContain('ico-bad');
        expect(row({ pageError: 'Windows could not open your browser.' })).toContain('role="alert">Windows could not open your browser.');
        expect(row({ component: { ...missing, presentNote: '2 of 3 SKSE files are already here.' } })).toContain('2 of 3 SKSE files are already here.');
        expect(row({ disabled: true })).toMatch(/<button[^>]*disabled=""[^>]*>Get SKSE/);
    });
    it('shows found, checked and already-installed states without a Get button or guide', () => {
        const vortex = row({ component: { ...missing, verified: true, cached: true }, found: { path: 'C:\\v\\a.7z', source: 'vortex' } });
        expect(vortex).toContain('Found in your Vortex downloads and checked.');
        expect(vortex).not.toContain('Get SKSE');
        expect(vortex).not.toContain('File to download');
        expect(row({ component: { ...missing, verified: true, cached: true } })).toContain('File checked.');
        expect(row({ component: { ...missing, verified: true, satisfiedInPlace: true }, found: { path: 'x', source: 'downloads' } })).toContain('Already installed in your Skyrim folder. nosblox uses it as is and never removes it.');
        expect(row({ component: { ...missing, verified: true, cached: true }, found: { path: 'x', source: 'mo2' } })).toContain('Mod Organizer 2 downloads');
    });
    const extras = (overrides: Partial<ComponentSetup> = {}) => renderToStaticMarkup(React.createElement(ComponentSetupExtras, { setup: {
        components: [missing], missing: [missing], found: {}, diagnoses: [], searched: [], watch: 'watching', watchError: '', enabled: true, announcement: '', opened: {}, pageErrors: {}, hover: false, dropErrors: [], checking: false,
        manualPath: '', manualError: '', restart: () => {}, checkManual: async () => {}, setManualPath: () => {}, ...overrides,
    } }));
    it('offers the drop zone, watch status, a live region and a collapsed manual path box', () => {
        const html = extras();
        expect(html).toContain('Drag the .7z or .zip file onto this window');
        expect(html).toContain('checks every 3 seconds');
        expect(html).toContain('<p class="status-line" role="status"></p>');
        expect(html).toMatch(/<details class="disclosure"><summary>Choose a file manually<\/summary>/);
        expect(html).not.toMatch(/<details[^>]* open/);
        expect(html).toContain('Downloaded file path<input type="text"');
        expect(html).not.toContain('type="file"');
        expect(html).not.toContain('Check again');
        expect(extras({ hover: true })).toContain('Drop the file to check it.');
    });
    it('offers Check again after the watch stops, and shows other wrong files and where it looks', () => {
        expect(extras({ watch: 'timeout' })).toMatch(/Stopped looking after 15 minutes\.<\/p><button class="small-btn">Check again/);
        expect(extras({ watch: 'failed', watchError: 'nosblox is busy.' })).toContain('Could not check your download folders. nosblox is busy.');
        const html = extras({ diagnoses: [{ path: 'C:\\d\\versionlib-1-6-1170-0.bin', component: null, code: 'UNSUPPORTED_RUNTIME', message: 'This is for Skyrim 1.6.1170.' }], searched: [{ source: 'vortex', path: 'C:\\v', exists: false }], announcement: 'SKSE found in your Downloads folder and checked.', dropErrors: [{ path: 'C:\\d\\setup.exe', message: 'Not an archive.' }] });
        expect(html).toContain('<b>versionlib-1-6-1170-0.bin</b>: This is for Skyrim 1.6.1170.');
        expect(html).toContain('Vortex: <code>C:\\v</code> (not found on this PC)');
        expect(html).toContain('role="status">SKSE found in your Downloads folder and checked.</p>');
        expect(html).toContain('<div role="alert"><p class="error-text wrong-file"><b>setup.exe</b>: Not an archive.</p></div>');
    });
    it('hides setup help once everything is satisfied, keeping only the live region', () => {
        const html = extras({ missing: [], components: [{ ...missing, verified: true }] });
        expect(html).toBe('<div class="setup-extras"><p class="status-line" role="status"></p></div>');
    });
    it('lists kept-in-place files and plain component notes in the plan details', () => {
        const plan: InstallPlan = { packageId: 'skycraft', adds: [], overwrites: [], externalState: [], firstLaunch: [], missing: [], trustApprovalRequired: false, digest: 'a'.repeat(64), keptInPlace: ['skse64_loader.exe', 'Data/SKSE/Plugins/version-1-7-104-0.bin'], componentNotes: [{ id: 'skse64', title: 'SKSE', satisfiedInPlace: true, note: 'SKSE is already installed in this Skyrim folder.' }] };
        const html = renderToStaticMarkup(React.createElement(PlanDetails, { plan, view: consentView(plan, { mock: false }) }));
        for (const text of ['Already installed, kept as they are', 'never removes them', '<code>skse64_loader.exe</code>', 'SKSE is already installed in this Skyrim folder.'])
            expect(html, text).toContain(text);
    });
});

describe('mock setup flow', () => {
    it('finds the file after Get, imports it and stops reporting it missing', async () => {
        const api = new MockApi(0);
        expect((await api.scanComponents({ import: true })).components.every(c => !c.cached && !c.found)).toBe(true);
        await api.openComponentPage('skse');
        const scan = await api.scanComponents({ import: true });
        expect(scan.components.find(c => c.id === 'skse')).toMatchObject({ cached: true, found: { source: 'downloads' } });
        expect((await api.getPackage('skycraft')).components.find(c => c.id === 'skse')?.verified).toBe(true);
        await expect(api.openComponentPage('unknown')).rejects.toThrow('Unknown component');
    });
    it('shows a Vortex find and a wrong-file example when files are still needed', async () => {
        const api = new MockApi(0);
        api.setScenario('manual-needed', 'normal');
        const scan = await api.scanComponents({ import: true });
        expect(scan.components.find(c => c.id === 'address-library')).toMatchObject({ cached: true, found: { source: 'vortex' } });
        expect(scan.diagnoses).toEqual([expect.objectContaining({ component: 'skse', code: 'GOG_BUILD' })]);
        expect(scan.searched.map(s => s.source)).toEqual(['downloads', 'vortex', 'mo2']);
        expect(JSON.stringify(scan)).not.toMatch(/https?:/);
    });
    it('simulates SKSE already in the Skyrim folder', async () => {
        const api = new MockApi(0);
        api.setScenario('in-place', 'normal');
        const pkg = await api.getPackage('skycraft');
        expect(pkg.components.map(c => [c.id, c.verified, !!c.satisfiedInPlace])).toEqual([['skse', true, true], ['address-library', false, false]]);
        expect((await api.scanComponents()).components[0]).toMatchObject({ satisfiedInPlace: true, cached: false });
    });
    it.each([
        ['C:\\Users\\you\\Downloads\\skse64_2_00_20_gog.7z', 'GOG_BUILD'],
        ['C:\\Users\\you\\Downloads\\Skyrim Script Extender (SKSE64) Steam.7z.crdownload', 'INCOMPLETE_DOWNLOAD'],
        ['C:\\Users\\you\\Downloads\\setup.exe', 'NOT_AN_ARCHIVE'],
        ['C:\\Users\\you\\Downloads\\holiday photos.zip', 'WRONG_FILE'],
        ['\\\\server\\share\\skse.7z', 'PATH_REQUIRED'],
        ['Downloads\\skse.7z', 'PATH_REQUIRED'],
    ])('refuses %s with %s', async (path, code) => {
        await expect(new MockApi(0).importComponentFile(path)).rejects.toMatchObject({ code });
    });
    it('identifies renamed files and refuses a file chosen for the wrong step', async () => {
        const api = new MockApi(0);
        expect((await api.importComponentFile('C:\\Users\\you\\Downloads\\Skyrim Script Extender (SKSE64) Steam (1).7z')).id).toBe('skse');
        await expect(api.importComponentFile('C:\\Downloads\\Address Library All in One.zip', 'skse')).rejects.toMatchObject({ code: 'WRONG_FILE' });
        expect((await api.importComponentFile('C:\\Downloads\\Address Library All in One.zip')).id).toBe('address-library');
        // A dropped folder holds every remaining file.
        api.setScenario('fresh', 'normal');
        const scan = await api.scanComponents({ import: true, dirs: ['D:\\MO2\\downloads'] });
        expect(scan.components.every(c => c.cached && c.found?.source === 'dir')).toBe(true);
        expect(scan.searched.at(-1)).toEqual({ source: 'dir', path: 'D:\\MO2\\downloads', exists: true });
    });
    it('needs no window to load and listens for nothing outside a browser', async () => {
        const stop = await new MockApi(0).onFileDrop({ hover: () => {}, drop: () => {} });
        expect(() => stop()).not.toThrow();
    });
});
