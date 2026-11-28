import { afterEach, describe, expect, it, vi } from 'vitest';
import html from '../index.html?raw';

const render = vi.hoisted(() => vi.fn());
vi.mock('react-dom/client', () => ({ createRoot: () => ({ render }) }));
vi.mock('../src/App', () => ({ App: () => null }));
vi.mock('../src/api/mock', () => ({ MockApi: class { setScenario() {} setPortScenario() {} setSignalScenario() {} } }));
vi.mock('../src/api/tauri', () => ({ TauriApi: class {} }));

afterEach(() => { vi.unstubAllGlobals(); vi.resetModules(); vi.clearAllMocks(); });

describe('window title', () => {
    it('starts with the real app title in index.html', () => {
        expect(html).toContain('<title>nosblox</title>');
        expect(html).not.toContain('Mock data');
    });
    it.each([true, false])('sets the mock title only outside Tauri: Tauri=%s', async real => {
        vi.resetModules();
        vi.stubGlobal('window', { ...(real ? { __TAURI__: {} } : {}), location: { search: '' } });
        const document = { title: 'nosblox', getElementById: () => ({}) };
        vi.stubGlobal('document', document);
        await import('../src/main');
        expect(document.title).toBe(real ? 'nosblox' : 'nosblox · Mock data');
        expect(render).toHaveBeenCalledOnce();
    });
});
