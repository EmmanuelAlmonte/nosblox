// SL4 rule 2 (docs/design/session-lifecycle.md section 8): the backend's session watcher sends
// `ports://session-changed`; the desktop API listens once, drops the cached port-status quietly
// (so the reads the event starts are fresh) and tells every page.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TauriApi } from '../src/api/tauri';
import { MockApi } from '../src/api/mock';
import { PORT_ID } from '../src/api/ports';

afterEach(() => { vi.unstubAllGlobals(); });

function host() {
    const listeners = new Map<string, () => void>();
    const unlisten = vi.fn();
    const listen = vi.fn(async (name: string, handler: () => void) => { listeners.set(name, handler); return unlisten; });
    const status = { session: { running: true } };
    const invoke = vi.fn(async () => status);
    vi.stubGlobal('window', { __TAURI__: { core: { invoke, Channel: class {} }, event: { listen } } });
    return { api: new TauriApi(), listen, listeners, unlisten, invoke };
}
const settle = () => new Promise(resolve => setTimeout(resolve, 0));

describe('SL4: ports://session-changed', () => {
    it('listens once for every page, makes the next port-status read fresh, and stops with the last page', async () => {
        const { api, listen, listeners, unlisten, invoke } = host();
        const first = vi.fn(); const second = vi.fn();
        const stopFirst = api.onSessionChanged(first); const stopSecond = api.onSessionChanged(second);
        await settle();
        expect(listen.mock.calls.map(call => call[0])).toEqual(['ports://session-changed']);
        await api.getPortStatus(PORT_ID);
        // A read within the cache's 2 s is served from it ...
        await api.getPortStatus(PORT_ID);
        expect(invoke).toHaveBeenCalledTimes(1);
        const generation = api.dataGeneration();
        listeners.get('ports://session-changed')!();
        expect(first).toHaveBeenCalledTimes(1); expect(second).toHaveBeenCalledTimes(1);
        // ... and after the event it asks the backend again, without a data-generation change.
        await api.getPortStatus(PORT_ID);
        expect(invoke).toHaveBeenCalledTimes(2);
        expect(api.dataGeneration()).toBe(generation);
        stopFirst(); await settle();
        expect(unlisten).not.toHaveBeenCalled();
        stopSecond(); await settle();
        expect(unlisten).toHaveBeenCalledTimes(1);
    });
    it('without the Tauri event API it does nothing (pages keep their timers)', () => {
        vi.stubGlobal('window', { __TAURI__: { core: { invoke: vi.fn() } } });
        const stop = new TauriApi().onSessionChanged(vi.fn());
        expect(typeof stop).toBe('function');
        stop();
    });
    it('the mock plays the event for its own moves and on request', () => {
        const api = new MockApi(0); const listener = vi.fn();
        const stop = api.onSessionChanged(listener);
        api.emitSessionChanged(); expect(listener).toHaveBeenCalledTimes(1);
        stop(); api.emitSessionChanged(); expect(listener).toHaveBeenCalledTimes(1);
    });
});
