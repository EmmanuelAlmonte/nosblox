import { afterEach, expect, it, vi } from 'vitest';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { checkDraft, DraftCatalogPreview } from '../src/components/checks/DraftManifestCheck';

afterEach(() => vi.unstubAllGlobals());

it('sends only the requested bounded paste and displays only allowlisted findings', async () => {
    const invoke = vi.fn().mockResolvedValue({ findings: ['license', 'artifact-hash'], preview: null });
    vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
    expect((await checkDraft('🦀'.repeat(16_385))).messages).toEqual(['Paste no more than 64 KiB of JSON.']);
    expect(invoke).not.toHaveBeenCalled();
    const text = '{"unknown":"private sample"}';
    expect((await checkDraft(text)).messages).toEqual(['Add the required license text.', 'Supply a valid SHA-256 pin for each declared artifact.']);
    expect(invoke).toHaveBeenCalledExactlyOnceWith('draft_manifest_check', { text });
    invoke.mockResolvedValueOnce({ findings: ['private raw error'], preview: null });
    expect((await checkDraft(text)).messages).toEqual(['Draft check unavailable.']);
    invoke.mockRejectedValueOnce(new Error('private host error'));
    expect((await checkDraft(text)).messages).toEqual(['Draft check unavailable.']);
    invoke.mockResolvedValueOnce({ findings: [], preview: null });
    expect((await checkDraft(text)).messages[0]).toContain('Nothing was approved');
});

it('shows only a noninteractive draft card from a passing preflight', async () => {
    const preview = { name: 'Example draft', version: '1.2', summary: 'One short description.' };
    const invoke = vi.fn().mockResolvedValue({ findings: [], preview: { ...preview, repo: 'private/no-show' } });
    vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
    const result = await checkDraft('{}');
    expect(result.preview).toEqual(preview);
    const html = renderToStaticMarkup(createElement(DraftCatalogPreview, { preview }));
    expect(html).toContain('Draft preview');
    expect(html).toContain('class="tile-title">Example draft');
    expect(html).toContain('Version 1.2');
    expect(html).toContain('One short description.');
    expect(html).not.toMatch(/<(?:a\s|button\b|img\b)|private\/no-show|Approved/);
    invoke.mockResolvedValueOnce({ findings: ['manifest-fields'], preview });
    expect((await checkDraft('{}')).preview).toBeNull();
});
