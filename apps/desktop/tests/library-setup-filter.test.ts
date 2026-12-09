import { isValidElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it, vi } from 'vitest';
import { catalogFixtures } from '../src/api/fixtures';
import { MyGamesContent } from '../src/screens/CatalogScreens';

const hook = vi.hoisted(() => ({ active: false, value: undefined as unknown }));
vi.mock('react', async importOriginal => {
    const actual = await importOriginal<typeof import('react')>();
    return { ...actual, useState: <T,>(initial: T) => {
        if (!hook.active) return actual.useState(initial);
        return [hook.value ?? initial, (next: T) => { hook.value = next; }];
    } };
});
function elements(node: unknown): ReactElement<Record<string, unknown>>[] {
    if (Array.isArray(node)) return node.flatMap(elements);
    if (!isValidElement<Record<string, unknown>>(node)) return [];
    return [node, ...elements(node.props.children)];
}

it('filters the existing library groups locally, leaves detected games visible, and resets no matches', () => {
    const base = { ...catalogFixtures[0]!, gamePresent: true, missingGameIds: [] };
    const installed = { ...base, id: 'example-installed', displayTitle: 'Installed example', state: 'installed' as const };
    const setup = { ...base, id: 'example-setup', displayTitle: 'Setup example', state: 'fresh' as const };
    const games = [{ id: 'skyrim', title: 'Detected local game', version: 'measured', source: 'Steam', note: '', policy: 'allowed' as const }];
    const noop = () => {};
    const render = (catalog = [installed, setup]) => {
        hook.active = true;
        try {
            return MyGamesContent({ load: { status: 'ready', data: { catalog, games } }, retry: noop, open: noop });
        } finally { hook.active = false; }
    };
    const select = (value: string) => {
        const dropdown = elements(render()).find(el => el.type === 'select')!;
        (dropdown.props.onChange as (event: { currentTarget: { value: string } }) => void)({ currentTarget: { value } });
    };
    try {
        expect(renderToStaticMarkup(render())).toMatch(/Installed example[\s\S]*Setup example/);
        select('setup');
        expect(renderToStaticMarkup(render())).not.toContain('Installed example');
        expect(renderToStaticMarkup(render())).toMatch(/Setup example[\s\S]*Detected local game/);
        select('installed');
        expect(renderToStaticMarkup(render())).toContain('Installed example');
        expect(renderToStaticMarkup(render())).not.toContain('Setup example');
        const noMatches = render([setup]);
        expect(renderToStaticMarkup(noMatches)).toContain('No library entries match this setup status.');
        expect(renderToStaticMarkup(noMatches)).toContain('Detected local game');
        const reset = elements(noMatches).find(el => el.type === 'button' && el.props.children === 'Show all setup statuses')!;
        (reset.props.onClick as () => void)();
        expect(renderToStaticMarkup(render([setup]))).toContain('Setup example');
        expect(renderToStaticMarkup(render([setup]))).not.toContain('No library entries match');
    } finally { hook.value = undefined; }
});
