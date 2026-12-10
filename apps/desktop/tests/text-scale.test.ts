import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TextScaleSettings } from '../src/components/TextScaleSettings';
import { readTextScale, restoreTextScale, setTextScale, TEXT_SCALE_KEY } from '../src/theme/textScale';

function mockPlatform(initial: string | null = null) {
    let value = initial;
    const localStorage = {
        getItem: vi.fn(() => value),
        setItem: vi.fn((_: string, next: string) => { value = next; }),
        removeItem: vi.fn(() => { value = null; }),
    };
    const invoke = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal('localStorage', localStorage);
    vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
    return { invoke, localStorage };
}

afterEach(() => vi.unstubAllGlobals());

describe('desktop text scaling', () => {
    it('labels the three supported sizes and restores the saved native zoom', async () => {
        const { invoke } = mockPlatform('130');
        expect(readTextScale()).toBe(130);
        const html = renderToStaticMarkup(createElement(TextScaleSettings));
        expect(html).toContain('100%');
        expect(html).toContain('115%');
        expect(html).toContain('130%');
        await restoreTextScale();
        expect(invoke).toHaveBeenCalledExactlyOnceWith('text_scale_set', { percent: 130 });
    });

    it('ignores unsupported values and persists only a successful change', async () => {
        const { invoke, localStorage } = mockPlatform('400');
        await restoreTextScale();
        expect(invoke).not.toHaveBeenCalled();
        const failure = new Error('Cannot zoom');
        invoke.mockRejectedValueOnce(failure);
        await expect(setTextScale(115)).rejects.toBe(failure);
        expect(localStorage.setItem).not.toHaveBeenCalled();
        await expect(setTextScale(115)).resolves.toBe(true);
        expect(localStorage.setItem).toHaveBeenCalledExactlyOnceWith(TEXT_SCALE_KEY, '115');
        await expect(setTextScale(100)).resolves.toBe(true);
        expect(localStorage.removeItem).toHaveBeenCalledExactlyOnceWith(TEXT_SCALE_KEY);
    });

    it('keeps the current zoom if local settings cannot be written', async () => {
        const { localStorage } = mockPlatform('100');
        localStorage.setItem.mockImplementationOnce(() => { throw new Error('Storage unavailable'); });
        await expect(setTextScale(130)).resolves.toBe(false);
        expect(readTextScale()).toBe(130);
        await expect(setTextScale(100)).resolves.toBe(true);
    });

    it('does not let startup restore overtake or overwrite a newer text-size choice', async () => {
        const { invoke, localStorage } = mockPlatform('130');
        let finishStartup!: () => void;
        const startupPending = new Promise<void>(resolve => { finishStartup = resolve; });
        const applied: number[] = [];
        invoke.mockImplementation(async (_command: string, { percent }: { percent: number }) => {
            if (percent === 130) await startupPending;
            applied.push(percent);
        });

        const startup = restoreTextScale();
        const manual = setTextScale(115);
        await Promise.resolve();
        const callsWhileStarting = invoke.mock.calls.length;
        finishStartup();
        await Promise.all([startup, manual]);

        expect(callsWhileStarting).toBe(1);
        expect(applied).toEqual([130, 115]);
        expect(localStorage.setItem).toHaveBeenCalledExactlyOnceWith(TEXT_SCALE_KEY, '115');
        expect(readTextScale()).toBe(115);
    });

    it('allows an explicit text-size change after startup restore fails', async () => {
        const { invoke, localStorage } = mockPlatform('130');
        invoke.mockRejectedValueOnce(new Error('Could not restore zoom'));
        await Promise.all([restoreTextScale(), setTextScale(115)]);
        expect(invoke.mock.calls.map(([, args]) => args.percent)).toEqual([130, 115]);
        expect(localStorage.setItem).toHaveBeenCalledExactlyOnceWith(TEXT_SCALE_KEY, '115');
    });
});
