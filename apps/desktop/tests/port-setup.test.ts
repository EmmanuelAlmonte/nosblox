import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { MockApi } from '../src/api/mock';
import { TauriApi } from '../src/api/tauri';
import { PORT_ID, PortTasks, idleSession, joinFailureText, plainPath, portError } from '../src/api/ports';
import { PortBuildDialog, PortChecklist, PortImportDialog, PortPlayDialog, PortTestDialog, droppedName, outputsKey, portOutcome, portReady, portSteps, sessionText, type PortPhase, type PortProblem, type PortView } from '../src/components/PortSetup';
import type { PortScenario, PortStatus } from '../src/api/types';
import { DEV_MODE_KEY, readDevMode, writeDevMode } from '../src/devMode';
import { DeveloperSettings } from '../src/screens/SettingsScreen';

// Contract fixtures: the exact JSON of the slice 1 and slice 2 CLI commands (ports-m4.md).
const rev = '5211c776e89616b8694ce2e3301f390d29bb899d';
const outputs = [
    { path: 'release/t6-session.exe', size: 1234567, sha256: 'a'.repeat(64) },
    { path: 'release/t6-client.exe', size: 7654321, sha256: 'b'.repeat(64) },
];
const cliStatus = (over: Partial<{ gameDir: string | null; missing: string[]; built: boolean; approved: boolean; imported: boolean; complete: boolean; running: boolean }> = {}): PortStatus => ({
    package: 'bo2rust',
    content: { gameDir: over.gameDir === undefined ? 'D:\\Games\\Black Ops II' : over.gameDir, missing: over.missing ?? [] },
    runtime: { rev, built: over.built ?? true, approved: over.approved ?? true, outputs: over.built === false ? [] : outputs },
    prepared: { imported: over.imported ?? true, complete: over.complete ?? true, seeded: true, digest: 'd'.repeat(64), dropped: ['client.skate_board'] },
    session: { ...idleSession(), running: over.running ?? false, id: over.running ? 's-1' : null, kind: over.running ? 'play' : null, address: over.running ? '127.0.0.1:28960' : null },
});
const cliPrepare = { package: 'bo2rust', rev, runtimeDir: 'C:\\Users\\you\\AppData\\Local\\nosblox\\ports\\bo2rust\\runtime\\' + rev, outputs, approved: true };
const cliLaunch = { package: 'bo2rust', sessionId: 's-1', server: '127.0.0.1:28960', clients: 2 };
const cliStop = { package: 'bo2rust', stopped: true, exits: [{ role: 'server', code: 0 }] };
const folders = { source: 'C:\\Users\\you\\Documents\\BO2Rust', gameDir: 'D:\\Games\\Black Ops II', assetsDir: 'C:\\Users\\you\\AppData\\Local\\nosblox\\ports\\bo2rust\\assets' };

const noop = () => {};
function render(view: PortView, options: { phase?: PortPhase; problem?: PortProblem | null; notice?: string; approved?: boolean; devMode?: boolean; details?: React.ReactNode } = {}): string {
    return renderToStaticMarkup(React.createElement(PortChecklist, {
        view, phase: options.phase ?? null, problem: options.problem ?? null, notice: options.notice ?? '', approved: options.approved ?? false,
        setApproved: noop, saveFolder: async () => {}, build: noop, approve: noop, importFolder: noop, play: noop, test: noop, stop: noop,
        devMode: options.devMode ?? false, details: options.details,
    }));
}
const TEST = 'Test on this PC (2 windows)';
/** The markup before and inside the collapsed Details. */
const split = (html: string) => { const at = html.indexOf('<details'); return { main: html.slice(0, at), details: html.slice(at) }; };
/** The button with exactly this label, and whether it is disabled. */
function button(html: string, label: string): { disabled: boolean } | null {
    const match = new RegExp(`<button([^>]*)>${label.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}</button>`).exec(html);
    return match ? { disabled: /\bdisabled=""/.test(match[1]!) } : null;
}
/** React escapes apostrophes in static markup. */
const html = (text: string) => text.replace(/'/g, '&#x27;');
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
        expect(button(html, 'Import')).toEqual({ disabled: true });
        expect(button(html, 'Play')).toEqual({ disabled: true });
        expect(button(html, 'Host for friends')).toBeNull();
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
    it('prepared folder missing: asks for the folder t6-prepare made and says where it goes', async () => {
        const view = await mockView('prepared-missing');
        const html = render(view);
        expect(ticks(html)).toBe(3);
        expect(html).toContain('Prepared folder imported and verified');
        expect(html).toContain('Make a prepared folder with BO2Rust’s <code>t6-prepare</code>, then import it.');
        expect(html).toContain(view.folders.assetsDir);
        // Import needs a typed folder first; the confirmation comes after.
        expect(button(html, 'Import')).toEqual({ disabled: true });
        expect(button(html, 'Play')).toEqual({ disabled: true });
        const incomplete = render({ status: cliStatus({ complete: false }), folders });
        expect(incomplete).toContain('The imported folder is incomplete. Import a complete one.');
        expect(button(incomplete, 'Play')).toEqual({ disabled: true });
        expect(render(view, { phase: 'importing' })).toContain('Importing and checking against your Black Ops 2 files');
    });
    it('ready: four checks done and Play is on', async () => {
        const view = await mockView('ready');
        const html = render(view);
        expect(portReady(view)).toBe(true);
        expect(ticks(html)).toBe(4);
        expect(button(html, 'Play')).toEqual({ disabled: false });
        expect(button(html, 'Host for friends')).toBeNull();
        expect(html).toContain('Imported (seeded from your BO2Rust prepared files). It matches your Black Ops 2 files.');
        expect(html).toContain('Off in this folder: Skate 3 board (not Black Ops 2 content).');
        expect(html).not.toContain('Finish the steps above');
        expect(html).toContain('BO2Rust <code>5211c776</code> is built.');
        expect(button(render(view, { phase: 'hosting' }), 'Opening lobby…')).toEqual({ disabled: true });
        expect(button(render(view, { phase: 'starting', devMode: true }), 'Starting…')).toEqual({ disabled: true });
    });
    it('running: Stop instead of Play', async () => {
        const html = render(await mockView('running'));
        expect(html).toContain('<b>Running:</b> 1 server and 2 game windows.');
        expect(button(html, 'Stop')).toEqual({ disabled: false });
        expect(button(html, 'Play')).toBeNull();
        expect(button(render(await mockView('running'), { phase: 'stopping' }), 'Stopping…')).toEqual({ disabled: true });
    });
    it('in your lobby: a short line and Stop', async () => {
        const html = render(await mockView('hosting'));
        expect(html).toContain('<b>In your lobby ·</b> friends can join with an invite.');
        expect(button(html, 'Stop')).toEqual({ disabled: false });
        expect(button(html, 'Play')).toBeNull();
        expect(html).not.toContain('Join code');
    });
    it('joining, joined and a failed join', async () => {
        const joining = render(await mockView('joining'));
        expect(joining).toContain('<b>Joining:</b> Connecting to your friend at 192.168.1.20:52144… Building the world can take 1–2 minutes.');
        expect(joining).not.toContain('Joined:');
        const view = await mockView('joining');
        view.status.session.join = { state: 'admitted' };
        expect(render(view)).toContain(html("<b>Joined:</b> Joined your friend's lobby at 192.168.1.20:52144."));
        const failed = render(await mockView('join-failed'));
        expect(failed).toContain(html("Can't reach your friend's PC. Use the same network; the host may need to allow BO2Rust in Windows Firewall."));
        expect(failed).toContain('role="alert"');
        expect(button(failed, 'Play')).toEqual({ disabled: false });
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
        expect(play).toContain('Opens your lobby and your game window.');
        expect(play).toContain('Windows may ask to allow <code>t6-session</code> through the firewall.');
        expect(play).not.toContain('2 game windows');
        const test = renderToStaticMarkup(React.createElement(PortTestDialog, { confirm: noop, cancel: noop }));
        expect(test).toContain('Test on this PC?');
        expect(test).toContain('Starts 1 server and 2 game windows on this PC');
        const build = renderToStaticMarkup(React.createElement(PortBuildDialog, { view: await mockView('not-built'), confirm: noop, cancel: noop }));
        expect(build).toContain('This runs BO2Rust’s build code on this PC. It can take many minutes.');
        expect(build).toContain('<code>5211c776</code>');
        expect(build).toContain('LLVM’s libclang on this PC. nosblox installs none of them; if one is missing, it says which and where to get it.');
        const view = await mockView('prepared-missing');
        const importing = renderToStaticMarkup(React.createElement(PortImportDialog, { view, path: 'E:\\Prepared\\raid', confirm: noop, cancel: noop }));
        expect(importing).toContain(`nosblox copies <code>E:\\Prepared\\raid</code> into <code>${view.folders.assetsDir}</code>`);
        expect(importing).toContain('The folder you chose is not changed.');
    });
});

describe('BO2Rust page: Play first, test behind Developer mode', () => {
    it('Developer mode off: one Play, no two-window test and no Host for friends', async () => {
        const html = render(await mockView('ready'));
        expect(button(html, 'Play')).toEqual({ disabled: false });
        expect(button(html, TEST)).toBeNull();
        expect(html).not.toContain('Host for friends');
        expect(html).toContain('Play opens your lobby. Invite friends on the same network to join.');
    });
    it('Developer mode on: the two-window test sits beside Play and follows the same rules', async () => {
        expect(button(render(await mockView('ready'), { devMode: true }), TEST)).toEqual({ disabled: false });
        expect(button(render(await mockView('prepared-missing'), { devMode: true }), TEST)).toEqual({ disabled: true });
        expect(button(render(await mockView('hosting'), { devMode: true }), TEST)).toBeNull();
    });
    it('incomplete setup: only the unfinished steps lead the page, with their fix, and Play is off', async () => {
        const { main, details } = split(render(await mockView('prepared-missing')));
        expect(main).toContain('Finish setting up');
        expect(main).toContain('Prepared folder imported and verified');
        expect(main).toContain('Make a prepared folder with BO2Rust’s <code>t6-prepare</code>');
        expect(button(main, 'Import')).toEqual({ disabled: true });
        expect(main.indexOf('Prepared folder imported')).toBeLessThan(main.indexOf('>Play<'));
        expect(main).not.toContain('Black Ops 2 files found');
        expect(main).not.toContain('Runtime built');
        expect(button(main, 'Play')).toEqual({ disabled: true });
        expect(details).toContain('Black Ops 2 files found');
        expect(details).toContain('Runtime approved');
    });
    it('complete setup: the checklist and release details sit in a collapsed Details', async () => {
        const html = render(await mockView('ready'), { details: React.createElement('div', { className: 'panel metadata' }, 'Archive sha256 Not provided') });
        const { main, details } = split(html);
        expect(html).toContain('<details class="port-details"><summary>Details</summary>');
        expect(html).not.toMatch(/<details[^>]*\bopen/);
        expect(main).not.toContain('port-steps');
        expect(main).not.toContain('Archive sha256');
        expect(main).toContain('Play with friends');
        for (const title of ['Black Ops 2 files found', 'Runtime built', 'Runtime approved', 'Prepared folder imported and verified', 'Off in this folder', 'Archive sha256 Not provided'])
            expect(details).toContain(title);
    });
    it('keeps Developer mode per device, off by default and off when storage fails', () => {
        const store = new Map<string, string>();
        vi.stubGlobal('localStorage', { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => { store.set(k, v); }, removeItem: (k: string) => { store.delete(k); } });
        expect(readDevMode()).toBe(false);
        expect(writeDevMode(true)).toBe(true);
        expect(store.get(DEV_MODE_KEY)).toBe('1');
        expect(readDevMode()).toBe(true);
        expect(renderToStaticMarkup(React.createElement(DeveloperSettings))).toMatch(/<input type="checkbox" checked=""\/>Show test controls/);
        writeDevMode(false);
        expect(readDevMode()).toBe(false);
        expect(renderToStaticMarkup(React.createElement(DeveloperSettings))).toContain('Developer mode');
        vi.stubGlobal('localStorage', { getItem: () => { throw new Error('denied'); }, setItem: () => { throw new Error('denied'); }, removeItem: () => { throw new Error('denied'); } });
        expect(readDevMode()).toBe(false);
        expect(writeDevMode(true)).toBe(false);
    });
});

describe('BO2Rust page rules', () => {
    it('derives each step from port-status alone', () => {
        expect(portSteps({ status: cliStatus(), folders }).map(s => s.done)).toEqual([true, true, true, true]);
        expect(portSteps({ status: cliStatus({ gameDir: null }), folders }).map(s => s.done)).toEqual([false, true, true, true]);
        // Approval without a build never counts.
        expect(portSteps({ status: cliStatus({ built: false, approved: true }), folders }).map(s => s.done)).toEqual([true, false, false, true]);
        expect(portReady({ status: cliStatus({ complete: false }), folders })).toBe(false);
        expect(portReady({ status: cliStatus({ imported: false, complete: false }), folders })).toBe(false);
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
        expect(portOutcome('importing', null)).toEqual({ notice: 'Imported and verified.', problem: null });
        // Join and host checks use the join texts, never the CLI wording.
        expect(portOutcome('joining', 'PREPARED_MISMATCH: digest differs (CLI exit 1)').problem).toEqual({ code: 'PREPARED_MISMATCH', text: "Your prepared BO2Rust folder differs from your friend's. Import the same folder." });
        expect(portOutcome('hosting', 'NO_LAN_ADDRESS: none (CLI exit 1)').problem?.text).toBe("This PC has no home-network address, so friends can't reach it.");
    });
    it('maps every join failure ID to plain text, and unknown or hostile ones to OTHER', () => {
        expect(joinFailureText('BAD_CODE:19')).toBe("Your friend's game refused this invite. It may be out of date; ask for a new one.");
        expect(joinFailureText('DIFFERENT_BUILD:protocol host=43 local=44')).toBe("Your BO2Rust uses a different network version than your friend's. Use the same version.");
        expect(joinFailureText('DIFFERENT_BUILD:world_sha256')).toBe("Your game files differ from the host's (world_sha256).");
        expect(joinFailureText('DIFFERENT_BUILD:\u0007bell')).toBe("Your game files differ from the host's.");
        expect(joinFailureText('REV_MISMATCH', { host: 'a'.repeat(40), local: 'b'.repeat(40) })).toBe('Your friend runs BO2Rust aaaaaaaa; you have bbbbbbbb. Use the same BO2Rust version.');
        for (const id of ['HOST_NOT_RUNNING', 'HOST_UNREACHABLE', 'LOCKED_OUT', 'FULL', 'HOST_LEFT', 'CANCELLED', 'INVITE_INVALID', 'PREPARED_VERIFY_FAILED', 'PREPARED_INCOMPLETE'])
            expect(joinFailureText(id)).not.toBe(joinFailureText('OTHER'));
        expect(joinFailureText('SOMETHING_NEW:x')).toBe('Joining failed. The session log has the details.');
        expect(joinFailureText('__proto__')).toBe('Joining failed. The session log has the details.');
        expect(droppedName('client.skate_board')).toBe('Skate 3 board (not Black Ops 2 content)');
        expect(droppedName('new.thing')).toBe('new.thing');
        expect(sessionText({ ...idleSession(), running: true, kind: 'play' })).toBe('1 server and 2 game windows.');
        expect(sessionText({ ...idleSession(), running: true, kind: 'host', address: '192.168.1.20:52144' })).toBe('friends can join with an invite.');
    });
    it('tells listeners about every action that starts, until they unsubscribe', async () => {
        const tasks = new PortTasks();
        const seen: string[] = [];
        const stop = tasks.onStart((id, task) => seen.push(`${id}:${task.kind}:${task.running}`));
        await tasks.run('bo2rust', 'joining', async () => 1);
        tasks.reset();
        await tasks.run('bo2rust', 'stopping', async () => 1);
        stop();
        await tasks.run('bo2rust', 'starting', async () => 1);
        expect(seen).toEqual(['bo2rust:joining:true', 'bo2rust:stopping:true']);
    });
    it('shows Windows verbatim folders the way people write them', () => {
        expect(plainPath(String.raw`\\?\C:\Program Files (x86)\Steam\steamapps\common\Call of Duty Black Ops II`)).toBe(String.raw`C:\Program Files (x86)\Steam\steamapps\common\Call of Duty Black Ops II`);
        expect(plainPath(String.raw`\\?\UNC\nas\games\BO2`)).toBe(String.raw`\\nas\games\BO2`);
        for (const path of [String.raw`D:\Games\Black Ops II`, String.raw`\\nas\games`, String.raw`\\.\C:\x`, String.raw`\\?\Volume{1}\x`, ''])
            expect(plainPath(path)).toBe(path);
        const html = render({ status: cliStatus({ gameDir: String.raw`\\?\C:\Games\BO2` }), folders });
        expect(html).toContain(String.raw`Found in <code>C:\Games\BO2</code>`);
        const missing = render({ status: cliStatus({ gameDir: String.raw`\\?\C:\Games\BO2`, missing: ['zone/all/mp_raid.ff'] }), folders });
        expect(missing).toContain(String.raw`Missing in <code>C:\Games\BO2</code>`);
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
        await expect(api.launchPort(PORT_ID, { confirmed: true })).rejects.toThrow('PREPARED_MISSING');
        await expect(api.hostPort(PORT_ID, { confirmed: true })).rejects.toThrow('PREPARED_MISSING');
        await expect(api.importPrepared(PORT_ID, 'E:\\Prepared', { confirmed: false })).rejects.toThrow('CONFIRMATION_REQUIRED');
        await expect(api.importPrepared(PORT_ID, 'Prepared', { confirmed: true })).rejects.toThrow('PATH_INVALID');
        await expect(api.importPrepared(PORT_ID, 'E:\\Prepared\\..\\Windows', { confirmed: true })).rejects.toThrow('PATH_INVALID');
        expect((await api.importPrepared(PORT_ID, ' E:\\Prepared ', { confirmed: true })).prepared).toMatchObject({ imported: true, complete: true });
        await expect(api.launchPort(PORT_ID, { confirmed: false })).rejects.toThrow('CONFIRMATION_REQUIRED');
        expect(await api.launchPort(PORT_ID, { confirmed: true })).toEqual({ package: 'bo2rust', sessionId: 'example-session-1', server: '127.0.0.1:28960', clients: 2 });
        expect((await api.getPortStatus(PORT_ID)).session).toMatchObject({ running: true, kind: 'play' });
        await expect(api.hostPort(PORT_ID, { confirmed: true })).rejects.toThrow('SESSION_RUNNING');
        expect((await api.stopPort(PORT_ID)).stopped).toBe(true);
        expect((await api.getPortStatus(PORT_ID)).session).toEqual(idleSession());
        await expect(api.hostPort(PORT_ID, { confirmed: false })).rejects.toThrow('CONFIRMATION_REQUIRED');
        expect(await api.hostPort(PORT_ID, { confirmed: true })).toEqual({ package: 'bo2rust', sessionId: 'example-session-2', address: '192.168.1.20:52144' });
        expect((await api.getPortStatus(PORT_ID)).session).toMatchObject({ running: true, kind: 'host', address: '192.168.1.20:52144' });
        await api.stopPort(PORT_ID);
    });
    it("joins a friend's BO2Rust lobby from a joinable invite and marks it joined once admitted", async () => {
        const api = new MockApi(0, { now: () => 1_000_000 });
        api.setPortScenario('ready');
        const invite = (await api.getInvites()).received.find(entry => entry.packageId === PORT_ID)!;
        expect(invite.state.state).toBe('joinable');
        expect(invite.compat).toEqual({ status: 'ready' });
        // The window sees only where to join.
        expect(JSON.stringify(invite)).not.toMatch(/code|protocol|prepared/);
        await expect(api.joinPort(invite.inviteId, { confirmed: false })).rejects.toThrow('CONFIRMATION_REQUIRED');
        await expect(api.joinPort('f'.repeat(32), { confirmed: true })).rejects.toThrow('SIGNAL_FLOW');
        expect(await api.joinPort(invite.inviteId, { confirmed: true })).toEqual({ package: 'bo2rust', sessionId: 'example-session-3', inviteId: invite.inviteId });
        expect((await api.getPortStatus(PORT_ID)).session).toMatchObject({ running: true, kind: 'join', join: { state: 'joining' } });
        await new Promise(resolve => setTimeout(resolve, 5));
        expect((await api.getPortStatus(PORT_ID)).session.join).toEqual({ state: 'admitted' });
        expect((await api.getInvites()).received.find(entry => entry.inviteId === invite.inviteId)!.state.state).toBe('joined');
        // A BO2Rust invite you sent never takes typed join details.
        const sent = (await api.getInvites()).hosted.find(entry => entry.packageId === PORT_ID)!;
        await expect(api.sendJoinDetails(sent.inviteId, { kind: 'port-lobby', host: '192.168.1.20', port: 1 })).rejects.toThrow('SIGNAL_INVALID');
    });
    it('a BO2Rust invite needs this PC set up before it can be joined', async () => {
        const api = new MockApi(0, { now: () => 1_000_000 });
        api.setPortScenario('ready');
        api.setPortScenario('approval');
        const invite = (await api.getInvites()).received.find(entry => entry.packageId === PORT_ID)!;
        expect(invite.compat).toEqual({ status: 'installRequired' });
        await expect(api.joinPort(invite.inviteId, { confirmed: true })).rejects.toThrow('PREPARED_MISMATCH');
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
        const cliImport = { package: 'bo2rust', prepared: cliStatus().prepared };
        const cliHost = { package: 'bo2rust', sessionId: 's-2', address: '192.168.1.20:52144' };
        const cliJoin = { package: 'bo2rust', sessionId: 's-3', inviteId: '4'.repeat(32) };
        const { api, invoke } = host({ port_status: cliStatus(), port_folders_get: folders, port_folder_set: folders, port_prepare: cliPrepare, port_launch: cliLaunch, port_stop: cliStop, port_assets_import: cliImport, port_host: cliHost, port_join: cliJoin });
        expect(await api.getPortStatus('bo2rust')).toEqual(cliStatus());
        expect(await api.getPortFolders('bo2rust')).toEqual(folders);
        await api.setPortFolder('bo2rust', 'gameDir', '  D:\\Games\\Black Ops II  ');
        await expect(api.preparePort('bo2rust', { confirmed: false })).rejects.toThrow('CONFIRMATION_REQUIRED');
        await expect(api.launchPort('bo2rust', { confirmed: false })).rejects.toThrow('CONFIRMATION_REQUIRED');
        expect(await api.preparePort('bo2rust', { confirmed: true })).toEqual(cliPrepare);
        await api.preparePort('bo2rust', { confirmed: true, approve: outputs });
        expect(await api.launchPort('bo2rust', { confirmed: true })).toEqual(cliLaunch);
        expect(await api.stopPort('bo2rust')).toEqual(cliStop);
        await expect(api.importPrepared('bo2rust', 'E:\\Prepared', { confirmed: false })).rejects.toThrow('CONFIRMATION_REQUIRED');
        await expect(api.hostPort('bo2rust', { confirmed: false })).rejects.toThrow('CONFIRMATION_REQUIRED');
        await expect(api.joinPort('4'.repeat(32), { confirmed: false })).rejects.toThrow('CONFIRMATION_REQUIRED');
        await expect(api.sendJoinDetails('6'.repeat(32), { kind: 'port-lobby', host: '192.168.1.20', port: 1 })).rejects.toThrow('SIGNAL_INVALID');
        expect(await api.importPrepared('bo2rust', '  E:\\Prepared  ', { confirmed: true })).toEqual(cliImport);
        expect(await api.hostPort('bo2rust', { confirmed: true })).toEqual(cliHost);
        expect(await api.joinPort('4'.repeat(32), { confirmed: true })).toEqual(cliJoin);
        expect(invoke.mock.calls).toEqual([
            ['port_status', { package: 'bo2rust' }],
            ['port_folders_get', { package: 'bo2rust' }],
            ['port_folder_set', { package: 'bo2rust', kind: 'gameDir', path: 'D:\\Games\\Black Ops II' }],
            ['port_prepare', { package: 'bo2rust', confirmed: true, approveNative: false }],
            ['port_prepare', { package: 'bo2rust', confirmed: true, approveNative: true, approved: [['release/t6-session.exe', 1234567, 'a'.repeat(64)], ['release/t6-client.exe', 7654321, 'b'.repeat(64)]] }],
            ['port_launch', { package: 'bo2rust', confirmed: true }],
            ['port_stop', { package: 'bo2rust' }],
            ['port_assets_import', { package: 'bo2rust', path: 'E:\\Prepared', confirmed: true }],
            ['port_host', { package: 'bo2rust', confirmed: true }],
            // Only the invite id leaves the window for a join.
            ['port_join', { inviteId: '4'.repeat(32), confirmed: true }],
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
