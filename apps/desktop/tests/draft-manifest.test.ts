import { afterEach, expect, it, vi } from 'vitest';
import { createElement, isValidElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { checkDraft, DraftCatalogPreview, DraftManifestCheck, DraftTipDeclarations } from '../src/components/checks/DraftManifestCheck';
import { draftMetadata } from '../src/components/checks/draftMetadata';

afterEach(() => vi.unstubAllGlobals());

const hooks = vi.hoisted(() => ({ state: [] as unknown[], index: 0 }));
vi.mock('react', async original => {
    const actual = await original<typeof import('react')>();
    const slot = (initial: unknown) => {
        const i = hooks.index++;
        if (!(i in hooks.state)) hooks.state[i] = initial;
        return i;
    };
    return { ...actual, useId: () => 'draft',
        useState: (initial: unknown) => {
            const i = slot(initial);
            return [hooks.state[i], (value: unknown) => { hooks.state[i] = value; }];
        },
        useRef: (initial: unknown) => hooks.state[slot({ current: initial })],
    };
});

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

it('shows only declared shortened keys and relative weights, without payout controls', async () => {
    const short = '79be667e…16f81798';
    const rows = [{ keyHint: short, role: 'author', weight: 3, address: 'not displayed' }, { keyHint: short, role: 'porter', weight: 1 }];
    const invoke = vi.fn().mockResolvedValue({ findings: [], preview: null, tipDeclarations: rows });
    vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
    const result = await checkDraft('{}');
    expect(result.tips).toEqual([
        { keyHint: short, role: 'author', weight: 3 }, { keyHint: short, role: 'porter', weight: 1 },
    ]);
    const html = renderToStaticMarkup(createElement(DraftTipDeclarations, { tips: result.tips! }));
    expect(html).toContain('Declared in this draft, not verified.');
    expect(html.match(/<li>/g)).toHaveLength(2);
    expect(html).toContain('Weight 3');
    expect(html).not.toMatch(/<button|<a\s|not displayed/);
    invoke.mockResolvedValueOnce({ findings: [], preview: null, tipDeclarations: [{ ...rows[0], keyHint: 'a'.repeat(64) }] });
    expect((await checkDraft('{}')).tips).toBeNull();
});

it('edits only existing v2 value spans and refuses duplicates or unknown shapes', () => {
    const source = String.raw`{"schema_version":2, "nested": {"title":"not this one", "pin":12e4},
        "ti\u0074le": "A \"quoted\": name", "summary": "\u0061 summary", "version":"1", "id":"untouched"}`;
    const fields = draftMetadata(source)!;
    expect(fields.original).toEqual({ title: 'A "quoted": name', summary: 'a summary' });
    expect(fields.replace({ title: 'New title', summary: fields.original.summary }))
        .toBe(source.replace(String.raw`"A \"quoted\": name"`, '"New title"'));
    expect(draftMetadata(source.replace('"pin":12e4', String.raw`"pin":12e4,"p\u0069n":2`))).toBeNull();
    expect(draftMetadata(source.replace('"version":"1"', '"title":"duplicate"'))).toBeNull();
    expect(draftMetadata(source.replace('"schema_version":2', '"schema_version":1'))).toBeNull();
    expect(draftMetadata(source.replace(String.raw`"\u0061 summary"`, '[]'))).toBeNull();
    expect(draftMetadata(source + ',')).toBeNull();
});

function elements(node: unknown): ReactElement<Record<string, unknown>>[] {
    if (Array.isArray(node)) return node.flatMap(elements);
    if (!isValidElement<Record<string, unknown>>(node)) return [];
    return [node, ...elements(node.props.children)];
}

it('validates the candidate before applying and never replaces a newer pasted draft', async () => {
    hooks.state = [];
    const source = '{"schema_version":2,"title":"First","summary":"Summary","id":"keep","version":"1"}';
    const next = source.replace('"First"', '"Edited"');
    const reply = (name: string) => ({ findings: [], preview: { name, summary: 'Summary', version: '1' } });
    let resolve!: (value: unknown) => void;
    const pending = new Promise(done => { resolve = done; });
    const invoke = vi.fn().mockResolvedValueOnce(reply('First'))
        .mockResolvedValueOnce({ findings: ['manifest-fields'], preview: null })
        .mockResolvedValueOnce(reply('Edited')).mockReturnValueOnce(pending);
    vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
    const tree = () => { hooks.index = 0; return elements(DraftManifestCheck()); };
    const field = (id: string) => tree().find(el => el.props.id === id)!.props;
    const input = (id: string, value: string) => (field(id).onChange as (event: unknown) => void)({ currentTarget: { value } });
    const click = (label: string) => (tree().find(el => el.type === 'button' && el.props.children === label)!.props.onClick as () => Promise<void>)();
    input('draft', source);
    await click('Check draft');
    input('draft-title', 'Edited');
    await click('Check and apply to draft text');
    expect(field('draft').value).toBe(source);
    await click('Check and apply to draft text');
    expect(invoke).toHaveBeenLastCalledWith('draft_manifest_check', { text: next });
    expect(field('draft').value).toBe(next);
    input('draft-title', 'Stale');
    const checking = click('Check and apply to draft text');
    input('draft', 'Newer pasted draft');
    resolve(reply('Stale'));
    await checking;
    expect(field('draft').value).toBe('Newer pasted draft');
    expect(tree().find(el => el.props.id === 'draft-title')).toBeUndefined();
});
