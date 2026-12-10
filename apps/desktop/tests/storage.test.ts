import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';
import { formatStorage, getStorageBreakdown, readStorage } from '../src/api/storage';
import { StoragePanel, StorageRows } from '../src/components/StorageBreakdown';

const usage = {
    builds: { bytes: 1536, partial: true },
    archives: { bytes: 0, partial: false },
    logs: { bytes: 16, partial: false },
};

describe('storage breakdown', () => {
    it('never rounds incomplete lower bounds upward, including immediately below a unit boundary', () => {
        const display = (value: number) => new Intl.NumberFormat(undefined, { maximumFractionDigits: 1 }).format(value);
        const partial = (bytes: number) => ({ bytes, partial: true });
        const html = renderToStaticMarkup(createElement(StorageRows, {
            usage: { builds: partial(1600), archives: partial(1024 ** 2 - 1), logs: partial(3) },
        }));
        expect(html).toContain(`<dt>Builds</dt><dd>At least ${display(1.5)} KiB</dd>`);
        expect(html).toContain(`<dt>Archives</dt><dd>At least ${display(1023.9)} KiB</dd>`);
        expect(html).toContain('<dt>Logs</dt><dd>At least 3 B</dd>');
        expect(formatStorage(1600)).toBe(`${display(1.6)} KiB`);
        expect(formatStorage(1024 ** 2, true)).toBe('1 MiB');
        expect(formatStorage(2 ** 53, true)).toBe(`${display(7.9)} PiB`);
    });
    it('displays only aggregate sizes and distinguishes incomplete totals', () => {
        const result = readStorage({
            ...usage,
            path: '/private/path',
            logs: { ...usage.logs, path: '/private/logs' },
        });
        expect(result).toEqual(usage);
        const html = renderToStaticMarkup(createElement(StorageRows, { usage: result }));
        expect(html).toContain('<dt>Builds</dt><dd>At least ' + formatStorage(1536) + '</dd>');
        expect(html).toContain('<dt>Archives</dt><dd>0 B</dd>');
        expect(html).toContain('<dt>Logs</dt><dd>16 B</dd>');
        expect(html).not.toContain('/private');
        expect(() => readStorage({ ...usage, logs: { bytes: -1, partial: false } })).toThrow('Could not read');
    });

    it('requires an explicit check and invokes the fixed read-only command without a path', async () => {
        const invoke = vi.fn().mockResolvedValue(usage);
        vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
        try {
            expect(renderToStaticMarkup(createElement(StoragePanel))).toContain('Check storage');
            expect(invoke).not.toHaveBeenCalled();
            await expect(getStorageBreakdown()).resolves.toEqual(usage);
            expect(invoke).toHaveBeenCalledExactlyOnceWith('storage_breakdown');
            invoke.mockRejectedValue(new Error('/private/path'));
            await expect(getStorageBreakdown()).rejects.toThrow(/^Could not read NosBlox storage on this device\.$/);
        } finally {
            vi.unstubAllGlobals();
        }
    });
});
