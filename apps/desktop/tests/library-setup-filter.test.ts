import { isValidElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it } from 'vitest';
import { catalogFixtures } from '../src/api/fixtures';
import { MyGamesContent } from '../src/screens/CatalogScreens';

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
    let setupFilter: NonNullable<Parameters<typeof MyGamesContent>[0]['setupFilter']> = 'all';
    const render = (catalog = [installed, setup]) => MyGamesContent({
        load: { status: 'ready', data: { catalog, games } }, retry: noop, open: noop,
        setupFilter, setSetupFilter: next => { setupFilter = next; },
    });
    const select = (value: string) => {
        const dropdown = elements(render()).find(el => el.type === 'select')!;
        (dropdown.props.onChange as (event: { currentTarget: { value: string } }) => void)({ currentTarget: { value } });
    };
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
});

it('filters only declared package platforms, keeps unknown separate, and never hides detected games', () => {
    const base = { ...catalogFixtures[0]!, gamePresent: true, missingGameIds: [], state: 'installed' as const };
    const catalog = [
        { ...base, id: 'one', displayTitle: 'Windows package', listedPlatforms: ['windows'] as const },
        { ...base, id: 'two', displayTitle: 'Mac package', listedPlatforms: ['macos'] as const },
        { ...base, id: 'three', displayTitle: 'Unknown package' },
    ];
    const games = [{ id: 'skyrim', title: 'Detected local game', version: 'measured', source: 'Steam', note: '', policy: 'allowed' as const }];
    const render = (platformFilter: Parameters<typeof MyGamesContent>[0]['platformFilter']) =>
        renderToStaticMarkup(MyGamesContent({ load: { status: 'ready', data: { catalog, games } }, open: () => {}, retry: () => {}, platformFilter }));
    const mac = render('macos');
    expect(mac).toContain('Mac package');
    expect(mac).not.toContain('Windows package');
    expect(mac).not.toContain('Unknown package');
    expect(mac).toContain('Detected local game');
    const unknown = render('unknown');
    expect(unknown).toContain('Unknown package');
    expect(unknown).not.toContain('Mac package');
    expect(render('all')).toContain('Windows package');
});
