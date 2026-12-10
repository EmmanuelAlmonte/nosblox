import { isValidElement, type ReactElement } from 'react';
import { afterEach, expect, it, vi } from 'vitest';
import { JoinTimingReport, joinTimingMarkdown } from '../src/components/JoinTimingReport';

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
afterEach(() => { hooks.values = []; vi.unstubAllGlobals(); });

it('formats only actual numeric durations and identifies the date and measured scope', () => {
    const date = new Date('2026-12-10T01:00:00Z');
    expect(joinTimingMarkdown([NaN, -1], date)).toBe('');
    const report = joinTimingMarkdown([125, Infinity, 2100], date);
    expect(report).toContain('Prepared on 2026-12-10 (UTC).');
    expect(report).toContain('| 1 | 0.13 s |');
    expect(report).toContain('| 2 | 2.10 s |');
    expect(report).toContain('native lobby confirmation');
    expect(report).toContain('Not measured here:');
    expect(report).not.toMatch(/\/private|NaN|Infinity|\bnsec\b/);
});

it('previews the explicitly read snapshot and never copies it automatically', () => {
    const writeText = vi.fn();
    vi.stubGlobal('navigator', { clipboard: { writeText } });
    const read = vi.fn<() => readonly number[]>().mockReturnValue([]);
    const render = () => { hooks.cursor = 0; return elements(JoinTimingReport({ read })); };
    const click = (caption: string) => {
        const button = render().find(el => el.type === 'button' && el.props.children === caption)!;
        (button.props.onClick as () => void)();
    };
    const preview = () => render().find(el => el.type === 'textarea')?.props;
    expect(read).not.toHaveBeenCalled();
    click('Show recent join times');
    expect(render().some(el => el.props.children === 'Preview Markdown playtest report')).toBe(false);
    read.mockReturnValue([1000]);
    click('Refresh join times');
    read.mockReturnValue([9000]);
    click('Preview Markdown playtest report');
    expect(preview()).toMatchObject({ readOnly: true, value: expect.stringContaining('| 1 | 1.00 s |') });
    expect(read).toHaveBeenCalledTimes(2);
    expect(writeText).not.toHaveBeenCalled();
    click('Refresh join times');
    expect(preview()).toBeUndefined();
});
