import { isValidElement, type ReactElement } from 'react';
import { afterEach, expect, it, vi } from 'vitest';
import { AppearanceBackupPanel } from '../src/components/AppearanceBackupPanel';
import { formatAppearanceBackup, readAppearanceBackup } from '../src/theme/appearanceBackup';

const hooks = vi.hoisted(() => ({ cursor: 0, values: [] as unknown[] }));
vi.mock('react', async importOriginal => ({
    ...await importOriginal<typeof import('react')>(),
    useState: <T,>(initial: T) => {
        const slot = hooks.cursor++;
        if (!(slot in hooks.values)) hooks.values[slot] = initial;
        return [hooks.values[slot], (next: T) => { hooks.values[slot] = next; }];
    },
    useRef: <T,>(initial: T) => {
        const slot = hooks.cursor++;
        if (!(slot in hooks.values)) hooks.values[slot] = { current: initial };
        return hooks.values[slot];
    },
}));
function elements(node: unknown): ReactElement<Record<string, unknown>>[] {
    if (Array.isArray(node)) return node.flatMap(elements);
    if (!isValidElement<Record<string, unknown>>(node)) return [];
    return [node, ...elements(node.props.children)];
}
afterEach(() => { hooks.values = []; vi.unstubAllGlobals(); });

it('allows only the versioned theme and scale, ignoring no extra fields', () => {
    const safe = formatAppearanceBackup('dark', 115);
    expect(readAppearanceBackup(safe)).toEqual({ version: 1, theme: 'dark', textScale: 115 });
    for (const invalid of [
        JSON.stringify({ ...JSON.parse(safe), identity: 'not permitted' }),
        '{"version":2,"theme":"dark","textScale":115}',
        '{"version":1,"theme":"custom.css","textScale":115}',
        '{"version":1,"theme":"dark","textScale":"115"}',
        '{"version":1,"theme":"dark","textScale":999}',
        safe + ' '.repeat(512),
        'not JSON',
    ]) expect(readAppearanceBackup(invalid)).toBeNull();
});

it('rejects even escaped duplicate backup keys instead of selecting a conflicting value', () => {
    expect(readAppearanceBackup(String.raw`{"version":1,"theme":"dark","th\u0065me":"light","textScale":115}`)).toBeNull();
});

it('previews without writing to the clipboard and applies only the reviewed backup', async () => {
    vi.stubGlobal('localStorage', { getItem: vi.fn(() => '130') });
    const writeText = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal('navigator', { clipboard: { writeText } });
    const apply = vi.fn().mockResolvedValue(true);
    const render = () => { hooks.cursor = 0; return elements(AppearanceBackupPanel({ theme: 'dark', apply })); };
    const button = (name: string) => render().find(el => el.type === 'button' && el.props.children === name);
    const click = (name: string) => { expect(button(name)).toBeDefined(); (button(name)!.props.onClick as () => void)(); };
    const paste = (value: string) => {
        const area = render().find(el => el.type === 'textarea' && !el.props.readOnly)!;
        (area.props.onChange as (event: { target: { value: string } }) => void)({ target: { value } });
    };
    expect(button('Copy backup')).toBeUndefined();
    click('Preview backup');
    const preview = render().find(el => el.type === 'textarea' && el.props.readOnly)?.props.value;
    expect(preview).toBe(formatAppearanceBackup('dark', 130));
    expect(writeText).not.toHaveBeenCalled();

    const wanted = formatAppearanceBackup('light', 115);
    paste(wanted); click('Review backup');
    expect(apply).not.toHaveBeenCalled();
    expect(button('Apply appearance backup')).toBeDefined();
    paste('invalid'); click('Review backup');
    expect(button('Apply appearance backup')).toBeUndefined();
    expect(apply).not.toHaveBeenCalled();
    paste(wanted); click('Review backup'); click('Apply appearance backup');
    await Promise.resolve();
    expect(apply).toHaveBeenCalledExactlyOnceWith({ version: 1, theme: 'light', textScale: 115 });
    expect(button('Apply appearance backup')).toBeUndefined();
});

it('cannot apply an outdated review after a new paste or start two restores from one review', async () => {
    let done!: (saved: boolean) => void;
    const apply = vi.fn(() => new Promise<boolean>(resolve => { done = resolve; }));
    const render = () => { hooks.cursor = 0; return elements(AppearanceBackupPanel({ theme: 'dark', apply })); };
    const button = (name: string) => render().find(el => el.type === 'button' && el.props.children === name)!.props.onClick as () => void;
    const paste = (value: string) => {
        const handler = render().find(el => el.type === 'textarea' && !el.props.readOnly)!.props.onChange as (event: unknown) => void;
        handler({ target: { value } });
    };
    paste(formatAppearanceBackup('light', 115));
    button('Review backup')();
    const stale = button('Apply appearance backup');
    paste(formatAppearanceBackup('dark', 130));
    stale();
    expect(apply).not.toHaveBeenCalled();
    button('Review backup')();
    const applyCurrent = button('Apply appearance backup');
    vi.stubGlobal('window', { __TAURI__: {}, __NOSBLOX_SAFE_LAUNCH__: true });
    applyCurrent();
    expect(apply).not.toHaveBeenCalled();
    vi.stubGlobal('window', {});
    applyCurrent(); applyCurrent();
    expect(apply).toHaveBeenCalledExactlyOnceWith({ version: 1, theme: 'dark', textScale: 130 });
    done(true);
    await Promise.resolve();
});
