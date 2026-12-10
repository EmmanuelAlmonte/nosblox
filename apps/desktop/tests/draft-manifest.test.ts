import { afterEach, expect, it, vi } from 'vitest';
import { checkDraft } from '../src/components/checks/DraftManifestCheck';

afterEach(() => vi.unstubAllGlobals());

it('sends only the requested bounded paste and displays only allowlisted findings', async () => {
    const invoke = vi.fn().mockResolvedValue(['license', 'artifact-hash']);
    vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
    expect(await checkDraft('🦀'.repeat(16_385))).toEqual(['Paste no more than 64 KiB of JSON.']);
    expect(invoke).not.toHaveBeenCalled();
    const text = '{"unknown":"private sample"}';
    expect(await checkDraft(text)).toEqual(['Add the required license text.', 'Supply a valid SHA-256 pin for each declared artifact.']);
    expect(invoke).toHaveBeenCalledExactlyOnceWith('draft_manifest_check', { text });
    invoke.mockResolvedValueOnce(['private raw error']);
    expect(await checkDraft(text)).toEqual(['Draft check unavailable.']);
    invoke.mockRejectedValueOnce(new Error('private host error'));
    expect(await checkDraft(text)).toEqual(['Draft check unavailable.']);
    invoke.mockResolvedValueOnce([]);
    expect((await checkDraft(text))[0]).toContain('Nothing was approved');
});
