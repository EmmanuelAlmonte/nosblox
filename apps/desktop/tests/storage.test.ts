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
