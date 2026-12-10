import { afterEach, expect, it, vi } from 'vitest';
import { applyTheme, readTheme, THEME_KEY, writeTheme } from '../src/theme/theme';
import { readTextScale, restoreTextScale, setTextScale, TEXT_SCALE_KEY } from '../src/theme/textScale';
import { safeLaunchActive } from '../src/theme/safeLaunch';

afterEach(() => vi.unstubAllGlobals());

it('uses process defaults across renderer reloads, without reading or changing saved appearance', async () => {
    const saved = { [THEME_KEY]: 'dark', [TEXT_SCALE_KEY]: '130' };
    const storage = {
        getItem: vi.fn((key: keyof typeof saved) => saved[key]),
        setItem: vi.fn(),
        removeItem: vi.fn(),
    };
    const invoke = vi.fn().mockResolvedValue(undefined);
    const host = { __TAURI__: { core: { invoke } } };
    vi.stubGlobal('localStorage', storage);
    vi.stubGlobal('window', Object.defineProperty({ ...host }, '__NOSBLOX_SAFE_LAUNCH__', { value: true }));
    expect(safeLaunchActive()).toBe(true);
    expect(readTheme()).toBe('system');
    const root = { dataset: { theme: 'dark' } };
    applyTheme(readTheme(), root);
    expect(root.dataset).not.toHaveProperty('theme');
    expect(readTextScale()).toBe(100);
    await restoreTextScale();
    expect(writeTheme('light')).toBe(false);
    await expect(setTextScale(115)).resolves.toBe(false);
    expect(invoke).not.toHaveBeenCalled();
    expect(storage.getItem).not.toHaveBeenCalled();
    expect(storage.setItem).not.toHaveBeenCalled();
    expect(storage.removeItem).not.toHaveBeenCalled();

    vi.resetModules(); // A fresh renderer receives the same native boot marker.
    const reloaded = await import('../src/theme/textScale');
    expect((await import('../src/theme/theme')).readTheme()).toBe('system');
    expect(reloaded.readTextScale()).toBe(100);
    await reloaded.restoreTextScale();
    expect(invoke).not.toHaveBeenCalled();

    vi.stubGlobal('window', { ...host, location: { search: '?safe-launch=true' } });
    expect(safeLaunchActive()).toBe(false);
    expect(readTheme()).toBe('dark');
    expect(reloaded.readTextScale()).toBe(130);
    await reloaded.restoreTextScale();
    expect(invoke).toHaveBeenCalledExactlyOnceWith('text_scale_set', { percent: 130 });
    expect(storage.setItem).not.toHaveBeenCalled();
    expect(storage.removeItem).not.toHaveBeenCalled();
});
