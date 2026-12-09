import { isValidElement, type ReactElement } from 'react';
import { afterEach, expect, it, vi } from 'vitest';
import { SupportActivityPanel } from '../src/components/SupportActivityPanel';
import { flushDiag, pendingDiag, record, resetDiag, setDiagSink } from '../src/diag';
import { supportActivityPreview } from '../src/supportActivity';

const hooks = vi.hoisted(() => ({ cursor: 0, values: [] as unknown[] }));
vi.mock('react', async importOriginal => ({
    ...await importOriginal<typeof import('react')>(),
    useState: <T,>(initial: T) => {
        const slot = hooks.cursor++;
        if (!(slot in hooks.values)) hooks.values[slot] = initial;
        return [hooks.values[slot], (next: T) => { hooks.values[slot] = next; }];
    },
}));
function elements(node: unknown): ReactElement<Record<string, unknown>>[] {
    if (Array.isArray(node)) return node.flatMap(elements);
    if (!isValidElement<Record<string, unknown>>(node)) return [];
    return [node, ...elements(node.props.children)];
}
const render = () => { hooks.cursor = 0; return elements(SupportActivityPanel()); };
const click = (caption: string) => {
    const button = render().find(el => el.type === 'button' && el.props.children === caption);
    expect(button).toBeDefined();
    (button!.props.onClick as () => void)();
};
afterEach(() => { hooks.values = []; resetDiag(); vi.unstubAllGlobals(); });

it('shows only a reviewed, allowlisted snapshot and never writes to the clipboard', () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal('navigator', { clipboard: { writeText } });
    setDiagSink(vi.fn());
    record('ui.error', {
        code: 'SERVER_EXITED', message: '/private/test.log --token sample-secret',
        relay: 'wss://private.example.test/path?q=diagnostic',
    }, { lvl: 'error', op: 'unique-operation', corr: 'unique-correlation' });
    record('ui.toast', { code: 'PRIVATE_UNKNOWN_FIELD', text: 'sensitive free text' }, { lvl: 'warn' });
    flushDiag();
    expect(pendingDiag()).toHaveLength(0);
    expect(render().find(el => el.type === 'textarea')).toBeUndefined();
    expect(writeText).not.toHaveBeenCalled();
    click('Preview launcher activity');
    const preview = render().find(el => el.type === 'textarea')?.props.value as string;
    expect(preview).toContain('Launcher error [error] · SERVER_EXITED');
    expect(preview).toContain('Message shown [warn]');
    expect(preview).not.toMatch(/private|sample-secret|unique-|PRIVATE_UNKNOWN_FIELD|sensitive free text/);
    record('ui.state', { state: 'sensitive-new-state' });
    expect(render().find(el => el.type === 'textarea')?.props.value).toBe(preview);
    expect(writeText).not.toHaveBeenCalled();
    expect(preview).not.toContain('State changed'); // The review cannot silently change before copy.
});

it('keeps at most 24 events from this run and drops the oldest', () => {
    record('ui.error', { code: 'GAME_MISSING' });
    for (let i = 0; i < 24; i++) record('ui.state', { state: 'ready' });
    const lines = supportActivityPreview().split('\n');
    expect(lines).toHaveLength(25);
    expect(lines[0]).toBe('NosBlox launcher activity');
    expect(lines.slice(1).every(line => line.endsWith('State changed'))).toBe(true);
});
