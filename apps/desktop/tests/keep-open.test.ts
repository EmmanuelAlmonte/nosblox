// SL1 (docs/design/session-lifecycle.md section 5): nosblox stays open while a game runs. The
// backend hides the window or asks before Quit; the window draws the one-time note and the quit
// dialog. No DOM here: the model, the content components and the API layer are tested directly.
import React, { isValidElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { KeepOpenModel, NOTE_KEY, QuitDialogContent, StaysOpenNote, closedQuit, keepOpenTexts, noteSeen, rememberNote } from '../src/components/KeepOpen';
import { Dialog } from '../src/components/shared';
import { MockApi } from '../src/api/mock';
import { TauriApi } from '../src/api/tauri';
import appSource from '../src/App.tsx?raw';

const memoryStorage = () => {
    const store = new Map<string, string>();
    vi.stubGlobal('localStorage', { getItem: (key: string) => store.get(key) ?? null, setItem: (key: string, value: string) => store.set(key, value), removeItem: (key: string) => store.delete(key) });
    return store;
};
const quitHtml = (model: KeepOpenModel) => renderToStaticMarkup(React.createElement(QuitDialogContent, { state: model.quit, onKeep: () => model.keepPlaying(), onStop: () => void model.stopAndQuit() }));
const buttons = (html: string) => [...html.matchAll(/<button[^>]*>[^<]*<\/button>/g)].map(match => match[0]).filter(button => !button.includes('Close dialog'));

afterEach(() => { vi.unstubAllGlobals(); vi.restoreAllMocks(); });

describe('SL1 quit dialog', () => {
    it('opens on the backend event with the approved texts and Keep playing first', () => {
        const api = new MockApi(0);
        const changed = vi.fn();
        const model = new KeepOpenModel(api, changed);
        const stop = api.onAppLifecycle({ staysOpen: () => model.staysOpen(), quitAsked: () => model.quitAsked() });
        expect(quitHtml(model)).toBe('');
        api.emitAppLifecycle('quit-asked');
        expect(model.quit).toEqual({ open: true, pending: false, error: '' });
        expect(changed).toHaveBeenCalledTimes(1);
        const html = quitHtml(model);
        expect(html).toContain(`<h2 id="`);
        expect(html).toContain('Your game is still running</h2>');
        expect(html).toContain("<p>If nosblox closes, friends can&#x27;t join you and your game can&#x27;t join them.</p>");
        expect(buttons(html)).toEqual(['<button class="btn btn-play">Keep playing</button>', '<button class="btn btn-danger">Stop the game and quit</button>']);
        stop();
        api.emitAppLifecycle('quit-asked');
        expect(changed).toHaveBeenCalledTimes(1);
    });
    it('Keep playing closes it and changes nothing else', async () => {
        const api = new MockApi(0);
        const stopGame = vi.spyOn(api, 'stopGameAndQuit');
        const model = new KeepOpenModel(api, () => {});
        model.quitAsked();
        model.keepPlaying();
        expect(model.quit).toEqual(closedQuit);
        expect(quitHtml(model)).toBe('');
        expect(stopGame).not.toHaveBeenCalled();
    });
    it('Escape and × are Keep playing: the dialog closes through its onClose', () => {
        const model = new KeepOpenModel(new MockApi(0), () => {});
        model.quitAsked();
        const onKeep = vi.fn(() => model.keepPlaying());
        // QuitDialogContent has no hooks: call it and read the Dialog it returns.
        const element = (QuitDialogContent as unknown as (props: object) => ReactElement)({ state: model.quit, onKeep, onStop: () => {} });
        expect(isValidElement(element) && element.type).toBe(Dialog);
        // The shared Dialog maps the native cancel (Escape) and its × to onClose.
        (element.props as { onClose: () => void }).onClose();
        expect(onKeep).toHaveBeenCalledTimes(1);
        expect(model.quit).toEqual(closedQuit);
    });
    it('Stop the game and quit calls the command with an op, disables both buttons while it runs and shows a returned error', async () => {
        const api = new MockApi(0);
        let fail!: (error: Error) => void;
        const stopGame = vi.spyOn(api, 'stopGameAndQuit').mockImplementation(() => new Promise<void>((_, reject) => { fail = reject; }));
        const model = new KeepOpenModel(api, () => {});
        model.quitAsked();
        const running = model.stopAndQuit();
        expect(stopGame).toHaveBeenCalledTimes(1);
        expect(stopGame.mock.calls[0]![0]).toMatch(/^ui-/);
        expect(model.quit).toEqual({ open: true, pending: true, error: '' });
        expect(buttons(quitHtml(model))).toEqual(['<button class="btn btn-play" disabled="">Keep playing</button>', '<button class="btn btn-danger" disabled="">Stopping the game…</button>']);
        // While Stop runs, Keep playing, Escape and a second Stop do nothing.
        model.keepPlaying();
        void model.stopAndQuit();
        expect(model.quit.pending).toBe(true);
        expect(stopGame).toHaveBeenCalledTimes(1);
        fail(new Error('STOP_FAILED: the session host did not answer (CLI exit 1)'));
        await running;
        expect(model.quit).toEqual({ open: true, pending: false, error: 'STOP_FAILED: the session host did not answer (CLI exit 1)' });
        const html = quitHtml(model);
        expect(html).toContain('<p class="error-text" role="alert">STOP_FAILED: the session host did not answer (CLI exit 1)</p>');
        expect(buttons(html)).toEqual(['<button class="btn btn-play">Keep playing</button>', '<button class="btn btn-danger">Stop the game and quit</button>']);
        // The player can keep playing after the failure.
        model.keepPlaying();
        expect(model.quit).toEqual(closedQuit);
    });
    it('on success the dialog stays waiting while nosblox exits', async () => {
        const api = new MockApi(0);
        vi.spyOn(api, 'stopGameAndQuit').mockResolvedValue();
        const model = new KeepOpenModel(api, () => {});
        model.quitAsked();
        await model.stopAndQuit();
        expect(model.quit).toEqual({ open: true, pending: true, error: '' });
    });
    it('without the command the dialog says so and stays open', async () => {
        const model = new KeepOpenModel({}, () => {});
        model.quitAsked();
        await model.stopAndQuit();
        expect(model.quit.pending).toBe(false);
        expect(model.quit.error).toContain('Stop on the game page');
    });
});

describe('SL1 note', () => {
    it('shows once on the stays-open event and not again after it was dismissed, also after a restart', () => {
        const store = memoryStorage();
        const api = new MockApi(0);
        const model = new KeepOpenModel(api, () => {});
        api.onAppLifecycle({ staysOpen: () => model.staysOpen(), quitAsked: () => model.quitAsked() });
        expect(renderToStaticMarkup(React.createElement(StaysOpenNote, { show: model.note, onDismiss: () => {} }))).toBe('');
        api.emitAppLifecycle('stays-open');
        expect(model.note).toBe(true);
        const html = renderToStaticMarkup(React.createElement(StaysOpenNote, { show: model.note, onDismiss: () => {} }));
        expect(html).toContain('<p role="status">nosblox stays open while your game runs. Stop the game to close it.</p>');
        expect(html).toContain('<button class="btn">Dismiss</button>');
        model.dismissNote();
        expect(model.note).toBe(false);
        expect(store.get(NOTE_KEY)).toBe('1');
        api.emitAppLifecycle('stays-open');
        expect(model.note).toBe(false);
        // A restarted app (a new model) reads the remembered note.
        const restarted = new KeepOpenModel(api, () => {});
        restarted.staysOpen();
        expect(restarted.note).toBe(false);
    });
    it('without browser storage it still shows once per run and never throws', () => {
        vi.stubGlobal('localStorage', { getItem: () => { throw new Error('blocked'); }, setItem: () => { throw new Error('full'); } });
        expect(noteSeen()).toBe(false);
        expect(rememberNote()).toBe(false);
        const model = new KeepOpenModel(new MockApi(0), () => {});
        model.staysOpen();
        expect(model.note).toBe(true);
        model.dismissNote();
        model.staysOpen();
        expect(model.note).toBe(false);
        vi.stubGlobal('localStorage', undefined);
        expect(noteSeen()).toBe(false);
        expect(rememberNote()).toBe(false);
    });
    it('keeps the approved wording', () => {
        expect(keepOpenTexts).toMatchObject({
            note: 'nosblox stays open while your game runs. Stop the game to close it.',
            title: 'Your game is still running',
            body: "If nosblox closes, friends can't join you and your game can't join them.",
            keep: 'Keep playing',
            stop: 'Stop the game and quit',
        });
    });
});

describe('SL1 API layer', () => {
    it('listens to the two backend events and calls app_stop_and_quit with the op', async () => {
        const listeners = new Map<string, () => void>();
        const unlisten = vi.fn();
        const invoke = vi.fn(async () => null);
        vi.stubGlobal('window', { __TAURI__: { core: { invoke, Channel: class {} }, event: { listen: vi.fn(async (name: string, handler: () => void) => { listeners.set(name, handler); return unlisten; }) } } });
        const api = new TauriApi();
        const staysOpen = vi.fn();
        const quitAsked = vi.fn();
        const stop = api.onAppLifecycle({ staysOpen, quitAsked });
        await Promise.resolve(); await Promise.resolve();
        expect([...listeners.keys()]).toEqual(['lifecycle://stays-open', 'lifecycle://quit-asked']);
        listeners.get('lifecycle://stays-open')!();
        listeners.get('lifecycle://quit-asked')!();
        expect([staysOpen.mock.calls.length, quitAsked.mock.calls.length]).toEqual([1, 1]);
        stop();
        expect(unlisten).toHaveBeenCalledTimes(2);
        listeners.get('lifecycle://quit-asked')!();
        expect(quitAsked).toHaveBeenCalledTimes(1);
        await api.stopGameAndQuit('ui-1-2-3');
        expect(invoke).toHaveBeenCalledWith('app_stop_and_quit', { diagOp: 'ui-1-2-3' });
        invoke.mockRejectedValueOnce('STOP_FAILED: no answer');
        await expect(api.stopGameAndQuit()).rejects.toThrow('STOP_FAILED: no answer');
        expect(invoke).toHaveBeenLastCalledWith('app_stop_and_quit', {});
    });
    it('the mock stops a running example game and never exits', async () => {
        const api = new MockApi(0);
        api.setPortScenario('hosting');
        expect((await api.getPortStatus('bo2rust')).session.running).toBe(true);
        await api.stopGameAndQuit();
        expect((await api.getPortStatus('bo2rust')).session.running).toBe(false);
        await api.stopGameAndQuit();
    });
    it('sits in the shell after the repair prompt', () => {
        expect(appSource).toContain('\n    <RepairBanner api={api} revision={revision} changed={refresh} notify={notify}/>\n    <KeepOpen api={api}/>\n');
    });
});
