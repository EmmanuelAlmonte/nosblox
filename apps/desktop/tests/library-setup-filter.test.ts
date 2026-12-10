import { isValidElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it, vi } from 'vitest';
import { App } from '../src/App';
import { remember } from '../src/api/cache';
import { catalogFixtures } from '../src/api/fixtures';
import { MockApi } from '../src/api/mock';
import { EntryTile } from '../src/components/EntryTile';
import { MyGames, MyGamesContent } from '../src/screens/CatalogScreens';

const hooks = vi.hoisted(() => ({ active: null as 'shell' | 'library' | null, cursor: 0, shell: [] as unknown[], library: [] as unknown[] }));
vi.mock('react', async original => {
    const react = await original<typeof import('react')>();
    return { ...react,
        useState: <T,>(initial: T | (() => T)) => {
            if (!hooks.active) return react.useState(initial);
            const storage = hooks[hooks.active], i = hooks.cursor++;
            if (!(i in storage)) storage[i] = typeof initial === 'function' ? (initial as () => T)() : initial;
            return [storage[i], (next: T | ((old: T) => T)) => {
                storage[i] = typeof next === 'function' ? (next as (old: T) => T)(storage[i] as T) : next;
            }];
        },
        useRef: <T,>(initial: T) => {
            if (!hooks.active) return react.useRef(initial);
            const storage = hooks[hooks.active], i = hooks.cursor++;
            if (!(i in storage)) storage[i] = { current: initial };
            return storage[i];
        },
        // Use existing cached catalog data, without launching effects or a relay.
        useEffect: (...args: Parameters<typeof react.useEffect>) => { if (!hooks.active) react.useEffect(...args); },
    };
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

it('keeps the screen’s filters when opening a catalog card and going back to My games', () => {
    const api = new MockApi(0);
    const base = { ...catalogFixtures[0]!, gamePresent: true, missingGameIds: [], state: 'installed' as const };
    const available = { ...base, id: 'demo-installed', displayTitle: 'Installed Mac card', listedPlatforms: ['macos'] as const };
    const other = { ...base, id: 'demo-setup', displayTitle: 'Windows setup card', state: 'fresh' as const, listedPlatforms: ['windows'] as const };
    remember(api, 'library', { catalog: [available, other], games: [] });
    const paint = <T,>(view: 'shell' | 'library', render: () => T): T => {
        hooks.active = view; hooks.cursor = 0;
        try { return render(); } finally { hooks.active = null; }
    };
    const shell = () => elements(paint('shell', () => App({ api, scenarios: api, initial: { page: 'games', packageId: 'skycraft', scenario: 'fresh', review: 'normal', modal: null } })));
    const library = () => {
        const node = shell().find(el => el.type === MyGames)!;
        const screen = paint('library', () => MyGames(node.props as Parameters<typeof MyGames>[0]));
        return MyGamesContent(screen.props as Parameters<typeof MyGamesContent>[0]);
    };
    const select = (index: number, value: string) => {
        const node = elements(library()).filter(el => el.type === 'select')[index]!;
        (node.props.onChange as (event: unknown) => void)({ currentTarget: { value } });
    };
    const choices = () => elements(library()).filter(el => el.type === 'select').map(el => el.props.value);
    hooks.shell = []; hooks.library = [];
    try {
        select(0, 'installed'); select(1, 'macos');
        expect(choices()).toEqual(['installed', 'macos']);
        const item = elements(library()).find(el => el.type === EntryTile)!;
        const card = EntryTile(item.props as Parameters<typeof EntryTile>[0]);
        const button = elements(card).find(el => el.props.className === 'tile-open')!;
        (button.props.onClick as () => void)();
        const details = shell().find(el => el.props.id === available.id && typeof el.props.back === 'function')!;
        expect(details).toBeDefined();
        expect(details.props).not.toHaveProperty('setupFilter');
        hooks.library = []; // MyGames really unmounts on the details route.
        (details.props.back as () => void)();
        expect(choices()).toEqual(['installed', 'macos']);
        expect(renderToStaticMarkup(library())).not.toContain('Windows setup card');
        hooks.shell = []; hooks.library = [];
        expect(choices()).toEqual(['all', 'all']); // New window starts with defaults; nothing persisted.
    } finally { hooks.shell = []; hooks.library = []; }
});
