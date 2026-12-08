import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { MockApi } from '../src/api/mock';
import { TauriApi } from '../src/api/tauri';
import { PORT_ID, PortTasks, idleSession, joinFailureText, plainPath, portError } from '../src/api/ports';
import { LocalLobbyRoster, PortChecklist, PortConsent, PortPlayControls, droppedName, outputsKey, portOutcome, portReady, portSetupSteps, portSteps, sessionLabel, sessionText, type PortActions, type PortPhase, type PortProblem, type PortStepKey, type PortView } from '../src/components/PortSetup';
import { isValidElement, type ReactElement } from 'react';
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
    runtime: { rev, built: over.built ?? true, approved: over.approved ?? true, outputs: over.built === false ? [] : outputs, reports: {}, diffs: {} },
    prepared: { imported: over.imported ?? true, complete: over.complete ?? true, seeded: true, digest: 'd'.repeat(64), dropped: ['client.skate_board'] },
    session: { ...idleSession(), running: over.running ?? false, id: over.running ? 's-1' : null, kind: over.running ? 'play' : null, address: over.running ? '127.0.0.1:28960' : null },
    evidence: null,
});
const cliPrepare = { package: 'bo2rust', rev, runtimeDir: 'C:\\Users\\you\\AppData\\Local\\nosblox\\ports\\bo2rust\\runtime\\' + rev, outputs, approved: true };
const cliLaunch = { package: 'bo2rust', sessionId: 's-1', server: '127.0.0.1:28960', clients: 2 };
const cliStop = { package: 'bo2rust', stopped: true, exits: [{ role: 'server', code: 0 }] };
const folders = { source: 'C:\\Users\\you\\Documents\\BO2Rust', gameDir: 'D:\\Games\\Black Ops II', assetsDir: 'C:\\Users\\you\\AppData\\Local\\nosblox\\ports\\bo2rust\\assets' };

const noop = () => {};
const actions = (over: Partial<PortActions> = {}): PortActions => ({ saveFolder: async () => {}, build: noop, approve: noop, importFolder: noop, play: noop, test: noop, stop: noop, home: noop, remove: noop, ...over });
function render(view: PortView, options: { phase?: PortPhase; problem?: PortProblem | null; notice?: string; devMode?: boolean; selected?: PortStepKey } = {}): string {
    return renderToStaticMarkup(React.createElement(PortChecklist, {
        view, phase: options.phase ?? null, problem: options.problem ?? null, notice: options.notice ?? '', devMode: options.devMode ?? false,
        selected: options.selected ?? null, actions: actions(),
    }));
}
const TEST = 'Test on this PC (2 windows)';
/** The button with exactly this label, and whether it is disabled. */
function button(html: string, label: string): { disabled: boolean } | null {
    const match = new RegExp(`<button([^>]*)>${label.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}</button>`).exec(html);
    return match ? { disabled: /\bdisabled=""/.test(match[1]!) } : null;
}
/** React escapes apostrophes in static markup. */
const html = (text: string) => text.replace(/'/g, '&#x27;');
/** Steps the stepper marks done. */
const ticks = (html: string) => (html.match(/data-state="done"/g) ?? []).length;
/** The step the stepper shows. */
const current = (html: string) => /data-state="current" aria-current="step"><span class="stepper-mark" aria-hidden="true">\d<\/span><span class="stepper-name">([^<]+)</.exec(html)?.[1];
async function mockView(scenario: PortScenario): Promise<PortView> {
    const api = new MockApi(0);
    api.setPortScenario(scenario);
    return { status: await api.getPortStatus(PORT_ID), folders: await api.getPortFolders(PORT_ID) };
}

afterEach(() => { vi.unstubAllGlobals(); });

describe('BO2Rust steps: every state, one step at a time', () => {
    it('missing files: the first step asks for the Black Ops 2 folder, and Play stays off', async () => {
        const view = await mockView('missing-files');
        const page = render(view);
        expect(current(page)).toBe('Your game files');
        expect(page).toContain('nosblox did not find Black Ops II on this PC. Locate your game files');
        expect(page).toContain('Black Ops II folder');
        expect(ticks(page)).toBe(0);
        expect(button(page, 'Play')).toBeNull();
        const play = render(view, { selected: 'play' });
        expect(button(play, 'Play')).toEqual({ disabled: true });
        expect(play).toContain('Finish the steps above to play.');
        // Asks once for the BO2Rust folder; no Build until it is saved.
        const build = render(view, { selected: 'built' });
        expect(build).toContain('Choose your BO2Rust folder once.');
        expect(button(build, 'Build')).toBeNull();
        expect(render(view, { selected: 'approved' })).toContain('After the build.');
    });
    it('missing files in a chosen folder: names each missing file and offers another folder', () => {
        const page = render({ status: cliStatus({ missing: ['zone/all/mp_raid.ff'] }), folders });
        expect(page).toContain('These files are missing in <code>D:\\Games\\Black Ops II</code>');
        expect(page).toContain('<code>zone/all/mp_raid.ff</code>');
        expect(page).toContain('value="D:\\Games\\Black Ops II"');
        expect(button(render({ status: cliStatus({ missing: ['x'] }), folders }, { selected: 'play' }), 'Play')).toEqual({ disabled: true });
    });
    it('not built: asks once for the BO2Rust folder, then Build says what it runs and builds with one click', async () => {
        const first = render(await mockView('not-built'));
        expect(current(first)).toBe('Build');
        expect(first).toContain('BO2Rust folder');
        expect(button(first, 'Build')).toBeNull();
        const page = render({ ...(await mockView('not-built')), folders });
        expect(page).toContain('From <code>C:\\Users\\you\\Documents\\BO2Rust</code>');
        expect(page).toContain('build code from that folder and approves the new files it produces on this PC.');
        expect(page).toContain('<code>5211c776</code>');
        expect(page).toContain('LLVM’s libclang on this PC. nosblox installs none of them; if one is missing, it says which and where to get it.');
        expect(button(page, 'Build')).toEqual({ disabled: false });
    });
    it('building: says it takes long, and nothing else can start', async () => {
        const view = await mockView('not-built');
        const page = render(view, { phase: 'building' });
        expect(page).toContain('Building… This can take many minutes. You can keep using nosblox.');
        expect(button(page, 'Build')).toBeNull();
        expect(button(render(view, { phase: 'building', selected: 'prepared' }), 'Import')).toEqual({ disabled: true });
        expect(button(render(view, { phase: 'building', selected: 'play' }), 'Play')).toEqual({ disabled: true });
        expect(button(page, 'Host for friends')).toBeNull();
    });
    it('approval needed: one consent step shows every file name, size and SHA-256, and Agree approves exactly those files', async () => {
        const view = await mockView('approval');
        const page = render(view, { notice: portOutcome('building', 'NATIVE_APPROVAL_REQUIRED: approve these outputs (CLI exit 1)').notice });
        expect(current(page)).toBe('Review and agree');
        expect(page).toContain('Build finished. Check the files, then approve them.');
        expect(page).not.toContain('role="alert"');
        const consent = renderToStaticMarkup(React.createElement(PortConsent, { view, phase: null, facts: [], onHowChecks: noop, approve: noop }));
        for (const file of view.status.runtime.outputs) {
            expect(consent).toContain(`<b>${file.path}</b> · ${file.size.toLocaleString('en-US')} bytes`);
            expect(consent).toContain(`<code>${file.sha256}</code>`);
        }
        expect(consent).toContain('18,432,512 bytes');
        expect(consent).toContain('Here’s exactly what will happen');
        expect(consent).toContain('Approval is your consent, not a safety check.');
        expect(consent).not.toContain('type="checkbox"');
        expect(button(consent, 'Agree and approve')).toEqual({ disabled: false });
        expect(button(renderToStaticMarkup(React.createElement(PortConsent, { view, phase: 'approving', facts: [], onHowChecks: noop, approve: noop })), 'Approving…')).toEqual({ disabled: true });
        // The click sends exactly the outputs that were on screen.
        const approve = vi.fn();
        const tree = PortConsent({ view, phase: null, facts: [], onHowChecks: noop, approve });
        const all = (node: unknown): ReactElement<Record<string, unknown>>[] => Array.isArray(node) ? node.flatMap(all) : isValidElement<Record<string, unknown>>(node) ? [node, ...all(node.props.children)] : [];
        const agree = all(tree).find(el => el.type === 'button' && el.props.children === 'Agree and approve')!;
        (agree.props.onClick as () => void)();
        expect(approve).toHaveBeenCalledExactlyOnceWith(view.status.runtime.outputs);
    });
    it('prepared folder missing: asks for the folder t6-prepare made and says where it goes and what Import replaces', async () => {
        const view = await mockView('prepared-missing');
        const page = render(view);
        expect(current(page)).toBe('Add the game data');
        expect(ticks(page)).toBe(3);
        expect(page).toContain('Make a prepared folder with BO2Rust’s <code>t6-prepare</code>, then import it.');
        expect(page).toContain(view.folders.assetsDir);
        expect(page).toContain('It replaces the folder imported before, if any. The folder you chose is not changed.');
        // Import needs a typed folder first.
        expect(button(page, 'Import')).toEqual({ disabled: true });
        expect(button(render(view, { selected: 'play' }), 'Play')).toEqual({ disabled: true });
        const incomplete = render({ status: cliStatus({ complete: false }), folders });
        expect(incomplete).toContain('The imported folder is incomplete. Import a complete one.');
        expect(render(view, { phase: 'importing' })).toContain('Importing and checking against your Black Ops 2 files');
    });
    it('ready: four steps done and Play is on', async () => {
        const view = await mockView('ready');
        const page = render(view);
        expect(portReady(view)).toBe(true);
        expect(ticks(page)).toBe(4);
        expect(current(page)).toBe('Play');
        expect(button(page, 'Play')).toEqual({ disabled: false });
        expect(button(page, 'Host for friends')).toBeNull();
        expect(button(render(view, { phase: 'hosting' }), 'Opening lobby…')).toEqual({ disabled: true });
        expect(button(render(view, { phase: 'starting', devMode: true }), 'Starting…')).toEqual({ disabled: true });
    });
    it('running: Stop instead of Play', async () => {
        const page = render(await mockView('running'));
        expect(page).toContain('<b>Test running:</b> 1 server and 2 game windows on this PC (Developer mode).');
        expect(button(page, 'Stop')).toEqual({ disabled: false });
        expect(button(page, 'Play')).toBeNull();
        expect(button(render(await mockView('running'), { phase: 'stopping' }), 'Stopping…')).toEqual({ disabled: true });
    });
    it('in your lobby: a short line and Stop', async () => {
        const page = render(await mockView('hosting'));
        expect(page).toContain('<b>In your lobby ·</b> friends can join with an invite.');
        expect(button(page, 'Stop')).toEqual({ disabled: false });
        expect(button(page, 'Play')).toBeNull();
        expect(page).not.toContain('Join code');
    });
    it('keeps Stop available when the session host is gone', async () => {
        const view = await mockView('hosting');
        view.status.session.hostLost = true;
        const page = render(view);
        expect(page).toContain('The session host ended. Stop the remaining game before playing again.');
        expect(button(page, 'Stop')).toEqual({ disabled: false });
        expect(page).not.toContain('friends can join with an invite');
    });
    it('joining, joined and a failed join', async () => {
        const joining = render(await mockView('joining'));
        expect(joining).toContain('<b>Joining:</b> Connecting to your friend at 192.168.1.20:52144… Building the world can take 1–2 minutes.');
        expect(joining).not.toContain('Joined:');
        const view = await mockView('joining');
        view.status.session.join = { state: 'admitted' };
        expect(render(view)).toContain(html("<b>Joined:</b> Joined your friend's lobby at 192.168.1.20:52144."));
        const failed = render(await mockView('join-failed'));
        expect(failed).toContain(html("Can't reach your friend's lobby. It may have closed: ask your friend for a new invite. Otherwise, use the same network; the host may need to allow BO2Rust in Windows Firewall."));
        expect(failed).toContain('role="alert"');
        expect(button(failed, 'Play')).toEqual({ disabled: false });
    });
    it('error: shows the CLI message as plain text', async () => {
        const failure = 'SERVER_NOT_READY: the server did not say it was ready within 60 seconds. Its log is in the session folder (CLI exit 1)';
        const outcome = portOutcome('starting', failure);
        const page = render(await mockView('error'), { problem: outcome.problem });
        expect(page).toContain('<div class="notice error" role="alert"><p>The server did not say it was ready within 60 seconds. Its log is in the session folder</p></div>');
        expect(page).not.toContain('CLI exit');
        expect(page).not.toContain('SERVER_NOT_READY');
    });
    it('Play says what it opens and what Windows may ask, with no extra dialog', async () => {
        const page = render(await mockView('ready'));
        expect(page).toContain('Play opens your lobby and your game window.');
        expect(page).toContain('Windows may ask to allow <code>t6-session</code> through the firewall.');
        expect(page).toContain('Windows asks once: nosblox runs its BO2Rust server from one fixed path, so updates do not ask again.');
        expect(page).not.toContain('2 game windows');
        expect(page).not.toContain('<dialog');
        expect(render(await mockView('ready'), { devMode: true })).toContain('The test starts 1 server and 2 game windows on this PC');
    });
    it('steps come from port-status alone, plus Play', () => {
        expect(portSetupSteps({ status: cliStatus(), folders }).map(step => [step.id, step.done])).toEqual([['files', true], ['built', true], ['approved', true], ['prepared', true], ['play', false]]);
        expect(portSetupSteps({ status: cliStatus({ built: false, approved: true }), folders }).map(step => step.done)).toEqual([true, false, false, true, false]);
    });
    it('a blocklisted build keeps Play off on the Play step', async () => {
        const view = await mockView('ready');
        const facts = [{ kind: 'blocklist' as const, tone: 'danger' as const, label: 'On your blocklist', description: '', details: [], blocks: true }];
        const page = renderToStaticMarkup(React.createElement(PortChecklist, { view, phase: null, problem: null, notice: '', facts, actions: actions() }));
        expect(button(page, 'Play')).toEqual({ disabled: true });
    });
});

describe('BO2Rust: Play first, test behind Developer mode', () => {
    it('Developer mode off: one Play, no two-window test and no Host for friends', async () => {
        const page = render(await mockView('ready'));
        expect(button(page, 'Play')).toEqual({ disabled: false });
        expect(button(page, TEST)).toBeNull();
        expect(page).not.toContain('Host for friends');
        expect(page).toContain('Invite friends on the same network to join.');
    });
    it('Developer mode on: the two-window test sits beside Play and follows the same rules', async () => {
        expect(button(render(await mockView('ready'), { devMode: true }), TEST)).toEqual({ disabled: false });
        expect(button(render(await mockView('prepared-missing'), { devMode: true, selected: 'play' }), TEST)).toEqual({ disabled: true });
        expect(button(render(await mockView('hosting'), { devMode: true }), TEST)).toBeNull();
    });
    it('complete setup: the Play step holds no file list, release details or hashes', async () => {
        const page = render(await mockView('ready'));
        expect(button(page, 'Play')).toEqual({ disabled: false });
        for (const gone of ['<details', 'Off in this folder', 'Licence', 'sha256', 'SHA-256', 'type="checkbox"'])
            expect(page).not.toContain(gone);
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
    it('game files found: names the folder in use and offers Change folder', () => {
        const page = render({ status: cliStatus(), folders }, { selected: 'files' });
        expect(page).toContain('Using your Black Ops II files in <code>D:\\Games\\Black Ops II</code>');
        expect(button(page, 'Change folder')).toEqual({ disabled: false });
        expect(page).not.toContain('Choose folder…');
    });
    it('offers the system folder picker only when the host has one', () => {
        const view = { status: cliStatus({ gameDir: null, missing: ['zone/all/common_mp.ff'] }), folders: { ...folders, gameDir: null } };
        const withPicker = renderToStaticMarkup(React.createElement(PortChecklist, {
            view, phase: null, problem: null, notice: '', devMode: false, selected: null, actions: actions({ pickFolder: async () => null }),
        }));
        expect(button(withPicker, 'Choose folder…')).toEqual({ disabled: false });
        expect(withPicker).toContain('Or type the folder and press Save.');
        expect(render(view)).not.toContain('Choose folder…');
    });
    it('the page offers the picker on macOS and Windows only, when the host has one', async () => {
        const { hasFolderPicker } = await import('../src/platform');
        vi.stubGlobal('navigator', { userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)' });
        expect(hasFolderPicker()).toBe(true);
        vi.stubGlobal('navigator', { userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)' });
        expect(hasFolderPicker()).toBe(true);
        vi.stubGlobal('navigator', { userAgent: 'Mozilla/5.0 (X11; Linux x86_64)' });
        expect(hasFolderPicker()).toBe(false);
    });
    it('on a Mac: a Mac path hint, and no Windows firewall line', async () => {
        vi.stubGlobal('navigator', { userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)' });
        const missing = render({ status: cliStatus({ gameDir: null, missing: ['zone/all/common_mp.ff'] }), folders: { ...folders, gameDir: null } });
        expect(missing).toContain('placeholder="/Users/…"');
        expect(missing).toContain('Copied from a Windows PC?');
        const ready = render(await mockView('ready'), { selected: 'play' });
        expect(ready).not.toContain('firewall');
    });
    it('derives each step from port-status alone', () => {
        expect(portSteps({ status: cliStatus(), folders }).map(s => s.done)).toEqual([true, true, true, true]);
        expect(portSteps({ status: cliStatus({ gameDir: null }), folders }).map(s => s.done)).toEqual([false, true, true, true]);
        // Approval without a build never counts.
        expect(portSteps({ status: cliStatus({ built: false, approved: true }), folders }).map(s => s.done)).toEqual([true, false, false, true]);
        expect(portReady({ status: cliStatus({ complete: false }), folders })).toBe(false);
        expect(portReady({ status: cliStatus({ imported: false, complete: false }), folders })).toBe(false);
    });
    it('an approval belongs to exactly the files shown', () => {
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
        expect(sessionText({ ...idleSession(), running: true, kind: 'play' })).toBe('1 server and 2 game windows on this PC (Developer mode).');
        expect(sessionText({ ...idleSession(), running: true, kind: 'host', address: '192.168.1.20:52144' })).toBe('friends can join with an invite.');
        // SD13: the window moved; this PC's own lobby still runs.
        const away = { ...idleSession(), running: true, kind: 'host' as const, address: '192.168.1.20:52144', connection: { state: 'remote' as const, server: '192.168.1.30:4567', player: 2 } };
        expect(sessionLabel(away, 'Alex')).toBe("Playing in Alex's lobby ·");
        expect(sessionLabel(away)).toBe("Playing in a friend's lobby ·");
        expect(sessionText(away)).toBe('your own lobby stays open.');
        expect(sessionLabel({ ...away, connection: { state: 'menu', server: null, player: null } })).toBe('On the game menu ·');
        expect(sessionLabel({ ...away, connection: { state: 'own', server: away.address, player: 0 } })).toBe('In your lobby ·');
        // macOS blocked the join (control.rs): the text names the setting, not the session log.
        expect(joinFailureText('LOCAL_NETWORK_BLOCKED')).toContain('press Stop, then Play');
        expect(joinFailureText('LOCAL_NETWORK_BLOCKED')).toContain('Privacy & Security > Local Network and turn on nosblox');
        for (const id of ['JOIN_CODE_REJECTED', 'LOBBY_FULL', 'BASELINE_MISMATCH', 'LOCAL_NETWORK_BLOCKED', 'SWITCH_TIMEOUT', 'SWITCH_UNSUPPORTED'])
            expect(joinFailureText(id)).not.toBe(joinFailureText('OTHER'));
    });
    it('SD13: Back to my lobby shows only while the running window is away', () => {
        const view = (connection: PortStatus['session']['connection']): PortView => ({
            status: { ...cliStatus(), session: { ...idleSession(), running: true, id: 's-2', kind: 'host', address: '192.168.1.20:52144', connection } },
            folders, lobbyHost: 'Alex',
        });
        const html = (connection: PortStatus['session']['connection'], home?: () => void) =>
            renderToStaticMarkup(React.createElement(PortPlayControls, { view: view(connection), phase: null, devMode: false, play: noop, test: noop, stop: noop, home }));
        const away = html({ state: 'remote', server: '192.168.1.30:4567', player: 2 }, noop);
        expect(away).toContain('Playing in Alex&#x27;s lobby');
        expect(away).toContain('Back to my lobby');
        expect(html({ state: 'menu', server: null, player: null }, noop)).toContain('Back to my lobby');
        expect(html({ state: 'own', server: '192.168.1.20:52144', player: 0 }, noop)).not.toContain('Back to my lobby');
        expect(html(null, noop)).not.toContain('Back to my lobby');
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
        const missing = render({ status: cliStatus({ gameDir: String.raw`\\?\C:\Games\BO2`, missing: ['zone/all/mp_raid.ff'] }), folders });
        expect(missing).toContain(String.raw`These files are missing in <code>C:\Games\BO2</code>`);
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
    it("joins a friend's BO2Rust lobby from a joinable invite: opens the own lobby, moves its window and marks it joined", async () => {
        const api = new MockApi(0, { now: () => 1_000_000 });
        api.setPortScenario('ready');
        const invite = (await api.getInvites()).received.find(entry => entry.packageId === PORT_ID)!;
        expect(invite.state.state).toBe('joinable');
        expect(invite.compat).toEqual({ status: 'ready' });
        // The window sees only where to join.
        expect(JSON.stringify(invite)).not.toMatch(/code|protocol|prepared/);
        await expect(api.joinPort(invite.inviteId, { confirmed: false })).rejects.toThrow('CONFIRMATION_REQUIRED');
        await expect(api.joinPort('f'.repeat(32), { confirmed: true })).rejects.toThrow('SIGNAL_FLOW');
        const joined = await api.joinPort(invite.inviteId, { confirmed: true });
        expect(joined).toMatchObject({ package: 'bo2rust', sessionId: 'example-session-2', op: 'join', state: 'admitted', inviteId: invite.inviteId });
        expect((await api.getPortStatus(PORT_ID)).session).toMatchObject({ running: true, kind: 'host', connection: { state: 'remote', server: joined.server } });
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
    it('SD13: a join waits for a Play still opening, then moves its window; nothing is stopped', async () => {
        const cliJoin = { package: 'bo2rust', sessionId: 's-2', op: 'join', state: 'admitted', server: '192.168.1.30:4567', inviteId: '4'.repeat(32) };
        const cliHost = { package: 'bo2rust', sessionId: 's-2', address: '192.168.1.20:52144' };
        const { api, invoke } = host({ port_stop: cliStop, port_join: cliJoin });
        let finishHost!: () => void;
        invoke.mockImplementationOnce(() => new Promise(resolve => { finishHost = () => resolve(cliHost); }));
        const hosting = api.hostPort(PORT_ID, { confirmed: true });
        const joined = api.joinPort('4'.repeat(32), { confirmed: true });
        for (let i = 0; i < 5; i++) await Promise.resolve();
        const names = () => invoke.mock.calls.map(call => call[0]);
        // The lobby is still opening: the join waits; nothing is stopped.
        expect(names()).toEqual(['port_host']);
        finishHost();
        expect(await hosting).toEqual(cliHost);
        expect(await joined).toEqual(cliJoin);
        expect(names()).toEqual(['port_host', 'port_join']);
        expect(invoke.mock.calls[1]).toEqual(['port_join', { inviteId: '4'.repeat(32), confirmed: true }]);
        // A build is never waited for: the join reports PORT_BUSY.
        const { api: other, invoke: otherInvoke } = host({ port_join: cliJoin });
        otherInvoke.mockImplementationOnce(() => new Promise<never>(() => {}));
        void other.preparePort(PORT_ID, { confirmed: true });
        await expect(other.joinPort('4'.repeat(32), { confirmed: true })).rejects.toThrow(/^PORT_BUSY/);
        expect(otherInvoke.mock.calls.map(call => call[0])).toEqual(['port_prepare']);
    });
    it('SD13: Back to my lobby and Leave send only the package and the op', async () => {
        const cliHome = { package: 'bo2rust', sessionId: 's-2', op: 'home', state: 'admitted', server: '192.168.1.20:52144' };
        const { api, invoke } = host({ port_switch: cliHome });
        expect(await api.switchPort(PORT_ID, 'home')).toEqual(cliHome);
        await expect(api.switchPort(PORT_ID, 'stop' as 'home')).rejects.toThrow(/^UNKNOWN_SWITCH/);
        expect(invoke.mock.calls).toEqual([['port_switch', { package: 'bo2rust', op: 'home' }]]);
    });
    it.each(['getPortStatus', 'getPortFolders'] as const)('%s can retry an IPC call that never returned', async method => {
        vi.useFakeTimers();
        try {
            const { api, invoke } = host({});
            let resolveLate!: (value: unknown) => void;
            invoke.mockImplementationOnce(() => new Promise(resolve => { resolveLate = resolve; }));
            const first = api[method](PORT_ID);
            const expired = expect(first).rejects.toThrow('Checking BO2Rust took too long.');
            await vi.advanceTimersByTimeAsync(30_000);
            await expired;

            const result = method === 'getPortStatus' ? cliStatus() : folders;
            invoke.mockResolvedValueOnce(result);
            await expect(api[method](PORT_ID)).resolves.toEqual(result);
            resolveLate({});
            await expect(api[method](PORT_ID)).resolves.toEqual(result);
            expect(invoke).toHaveBeenCalledTimes(2);
        } finally {
            vi.useRealTimers();
        }
    });
    it('sends only the package id, the folder kind and path, and explicit consent', async () => {
        const cliImport = { package: 'bo2rust', prepared: cliStatus().prepared };
        const cliHost = { package: 'bo2rust', sessionId: 's-2', address: '192.168.1.20:52144' };
        const cliJoin = { package: 'bo2rust', sessionId: 's-3', inviteId: '4'.repeat(32) };
        const { api, invoke } = host({ port_status: cliStatus(), port_folders_get: folders, port_folder_set: folders, port_folder_pick: { path: '/Users/you/Games/BO2' }, port_prepare: cliPrepare, port_launch: cliLaunch, port_stop: cliStop, port_assets_import: cliImport, port_host: cliHost, port_join: cliJoin });
        expect(await api.getPortStatus('bo2rust')).toEqual(cliStatus());
        expect(await api.getPortFolders('bo2rust')).toEqual(folders);
        await api.setPortFolder('bo2rust', 'gameDir', '  D:\\Games\\Black Ops II  ');
        expect(await api.pickPortFolder('bo2rust', 'gameDir')).toBe('/Users/you/Games/BO2');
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
            ['port_folder_pick', { package: 'bo2rust', kind: 'gameDir' }],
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

it('marks only the local window seat as you in an owned lobby', () => {
    const session: PortStatus['session'] = {
        ...idleSession(), running: true, kind: 'host',
        lobby: { phase: 'lobby', max: 8, host: 1, players: [{ seat: 1, name: 'Alex' }, { seat: 9, name: 'Alex' }] },
        connection: { state: 'own', server: '127.0.0.1:28960', player: 1 },
    };
    const home = renderToStaticMarkup(React.createElement(LocalLobbyRoster, { session }));
    expect(home).toContain('<bdi>Alex</bdi> (you)');
    expect(home.match(/\(you\)/g)).toHaveLength(1);
    expect(home).toContain('2 of 8');
    const away = { ...session, connection: { ...session.connection!, state: 'remote' as const } };
    expect(renderToStaticMarkup(React.createElement(LocalLobbyRoster, { session: away }))).not.toContain('(you)');
});
