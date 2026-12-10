import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { LauncherApi } from '../src/api/types';
import { catalogFixtures } from '../src/api/fixtures';
import indexHtml from '../index.html?raw';
import railSource from '../src/components/NavRail.tsx?raw';

const noop = () => {};
const api = {} as LauncherApi; // Static presentation never invokes an API or mutates an installation.
const originalWindow = Object.getOwnPropertyDescriptor(globalThis, 'window');
async function modules(real: boolean) {
    vi.resetModules();
    vi.stubGlobal('window', real ? { __TAURI__: {} } : {});
    return {
        ...await import('../src/App'),
        ...await import('../src/components/NavRail'),
        ...await import('../src/screens/PlayTogetherScreen'),
        ...await import('../src/screens/HomeScreen'),
        ...await import('../src/screens/CatalogScreens'),
        ...await import('../src/screens/SettingsScreen'),
        ...await import('../src/features'),
    };
}
afterEach(() => {
    vi.unstubAllGlobals();
    if (originalWindow) Object.defineProperty(globalThis, 'window', originalWindow);
    else Reflect.deleteProperty(globalThis, 'window');
    vi.resetModules();
});
// verification-and-tips.md 3.10: the tip paid from the player's own wallet is on in the desktop
// app, and it does not turn the mock payment preview (NWC, phone, caps, routing) on with it.
const app = (App: Awaited<ReturnType<typeof modules>>['App'], page: string, modal: 'tip' | 'invite' | null = null) => renderToStaticMarkup(React.createElement(App, {
    api, scenarios: { setScenario: noop }, initial: { page: page as never, packageId: 'skycraft', scenario: 'fresh', review: 'normal', modal },
}));
it('renders the native launcher surfaces with no installed games or packages', async () => {
    const { App, HomeContent, DiscoverContent, MyGamesContent } = await modules(true);
    const { TauriApi } = await import('../src/api/tauri');
    const { primaryAction } = await import('../src/api/policy');
    const responses: Record<string, unknown> = {
        catalog_list: [{ id: 'skycraft', version: '0.1.2', repo: 'https://github.com/chasmlol/SkyCraft', artifacts: [], passthrough: {} }],
        games_detect: { games: [], minecraft_java: { registered: false } },
        components_list: { components: [] },
        status: [],
    };
    const invoke = vi.fn(async (command: string) => {
        if (!Object.hasOwn(responses, command)) throw new Error('Unexpected fixture command');
        return responses[command];
    });
    vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
    const native = new TauriApi();
    const [catalog, games] = await Promise.all([native.listCatalog(), native.detectGames()]);
    expect(games).toEqual([]);
    expect(catalog).toHaveLength(1);
    expect(primaryAction(catalog[0]!)).toMatchObject({ kind: 'get-game' });
    const common = { open: noop, retry: noop };
    const load = { status: 'ready' as const, data: catalog };
    const home = renderToStaticMarkup(React.createElement(HomeContent, { ...common, load, online: null, together: noop, discover: noop }));
    const discover = renderToStaticMarkup(React.createElement(DiscoverContent, { ...common, load }));
    const inventory = renderToStaticMarkup(React.createElement(MyGamesContent, { ...common, load: { status: 'ready', data: { catalog, games } } }));
    expect(home).toContain('class="home"');
    expect(home).not.toContain('btn-play');
    expect(discover).toContain('SkyCraft');
    expect(inventory).toContain('No games found.');
    expect(inventory).toContain('Nothing installed yet.');
    expect(app(App, 'profile')).toContain('Profile</h1>');
    expect(invoke.mock.calls.map(([command]) => command).sort()).toEqual(Object.keys(responses).sort());
});
// verification-and-tips.md 3.10: the tip paid from the player's own wallet is on in the desktop
// app, and it does not turn the mock payment preview (NWC, phone, caps, routing) on with it.
describe('zap tips leave the mock payment preview off in the desktop app', () => {
    it('has no payment preview in the rail or Profile and renders no dialog for modal "tip" while zapTips is true', async () => {
        const { App, features, reviewShortcut } = await modules(true);
        expect(features.zapTips).toBe(true);
        expect(features.tips).toBe(false);
        // The rail never offers payments; nothing in it reads either tip flag.
        expect(railSource).not.toMatch(/zapTips|features\.tips|Tip payments|tipPayments/);
        const profile = app(App, 'profile');
        for (const text of ['Tip payments', 'Payment methods', 'Tip wallet (NWC)']) expect(profile).not.toContain(text);
        expect(app(App, 'home', 'tip')).not.toContain('<dialog');
        expect(reviewShortcut({ ctrlKey: true, shiftKey: true, code: 'KeyT' })).toBeNull();
    });
    it('control: the mock keeps its payment preview dialog, with zapTips on too', async () => {
        const { App, features } = await modules(false);
        expect(features.zapTips).toBe(true);
        expect(features.tips).toBe(true);
        const pending = app(App, 'home', 'tip');
        expect(pending).toContain('<dialog');
        expect(pending).toContain('role="status">Loading tip details');
        expect(pending).toContain('aria-label="Close dialog"');
    });
});
describe.each([true, false])('production feature boundary: Tauri=%s', real => {
    it('renders only supported rail controls in Tauri, preserving the mock ones', async () => {
        const { NavRail, mockMode } = await modules(real);
        expect(mockMode).toBe(!real);
        const html = renderToStaticMarkup(React.createElement(NavRail, { page: 'home', section: 'home', navigate: noop, summary: { online: 1, invites: 0 }, mockLabel: 'Mock data', openScenarios: real ? undefined : noop }));
        expect(html).toContain('nosblox');
        expect(html).toMatch(/>Home<.*>My games<.*>Discover<.*>Play together<.*>Profile</);
        expect(html).toContain('1 friend online');
        for (const text of ['>Create<', 'Mock data', 'Mock scenarios'])
            expect(html.includes(text), text).toBe(!real);
    });
    it('labels only the mock window title, starting from a plain base title', async () => {
        const { windowTitle } = await modules(real);
        expect(windowTitle()).toBe(real ? 'nosblox' : 'nosblox · Mock data');
        expect(indexHtml).toContain('<title>nosblox</title>');
    });
    it('shows friends and invites on Play together in both modes', async () => {
        const { PlayTogether } = await modules(real);
        const html = renderToStaticMarkup(React.createElement(PlayTogether, { api, revision: 0, open: noop, notify: noop }));
        expect(html).toContain('Play together</h1>');
        expect(html).toContain('Friends');
        expect(html).toContain('together-invites');
    });
    it.each(['tip', 'invite'] as const)('gates the %s dialog and keeps the mock entry', async modal => {
        const { App, reviewShortcut } = await modules(real);
        const html = app(App, 'home', modal);
        expect(html.includes('<dialog')).toBe(modal === 'invite' || !real);
        expect(html.includes('Mock data')).toBe(!real);
        expect(html).toContain('aria-label="Main"');
        expect(reviewShortcut({ ctrlKey: true, shiftKey: true, code: 'KeyT' })).toBe(real ? null : 'tip');
        expect(reviewShortcut({ ctrlKey: true, shiftKey: true, code: 'KeyD' })).toBe(real ? null : 'dev');
        expect(reviewShortcut({ ctrlKey: false, shiftKey: true, code: 'KeyT' })).toBeNull();
    });
    it('opens Profile in both modes and rejects the mock Create production route', async () => {
        const { App, Create, SettingsScreen } = await modules(real);
        expect(renderToStaticMarkup(React.createElement(Create, { api, revision: 0 })).includes('<section')).toBe(!real);
        const profile = renderToStaticMarkup(React.createElement(SettingsScreen, { api, revision: 0, saved: noop, notify: noop }));
        expect(profile).toContain('Profile</h1>');
        for (const text of ['System', 'Dark', 'Light', 'Show test controls']) expect(profile).toContain(text);
        expect(app(App, 'profile')).toContain('class="profile"');
        expect(app(App, 'settings')).toContain('class="profile"');
        expect(app(App, 'create').includes('class="home"')).toBe(real);
    });
    it('shows a single production package as a Discover shelf without catalog controls', async () => {
        const { DiscoverContent } = await modules(real);
        const html = renderToStaticMarkup(React.createElement(DiscoverContent, {
            open: noop, retry: noop, load: { status: 'ready', data: [catalogFixtures[0]!] },
        }));
        expect(html).toContain('Discover</h1>');
        expect(html).toContain('aria-label="Mods"');
        expect(html).not.toContain('aria-label="Rebuilt classics"');
        expect(html.match(/class="tile"/g)).toHaveLength(1);
        for (const text of ['discover-controls', 'type="search"', 'discover-sort'])
            expect(html, text).not.toContain(text);
    });
    it('puts SkyCraft and BO2Rust on shelves by kind', async () => {
        const { DiscoverContent } = await modules(real);
        const bo2 = catalogFixtures.find(pkg => pkg.id === 'bo2rust')!;
        const html = renderToStaticMarkup(React.createElement(DiscoverContent, {
            open: noop, retry: noop, load: { status: 'ready', data: [catalogFixtures[0]!, bo2] },
        }));
        expect(html.indexOf('aria-label="Mods"')).toBeLessThan(html.indexOf('SkyCraft'));
        expect(html.indexOf('aria-label="Rebuilt classics"')).toBeLessThan(html.indexOf(bo2.displayTitle));
        expect(html.indexOf('SkyCraft')).toBeLessThan(html.indexOf('aria-label="Rebuilt classics"'));
        expect(html.match(/class="tile"/g)).toHaveLength(2);
        // Tiles open the item page; Discover itself has no Play button.
        expect(html).not.toContain('btn-play');
        expect(html).not.toContain('class="feature');
    });
    it('offers search and filters once the list is long, and keeps an empty catalog free of controls', async () => {
        const { DiscoverContent } = await modules(real);
        const full = renderToStaticMarkup(React.createElement(DiscoverContent, { open: noop, retry: noop, load: { status: 'ready', data: catalogFixtures } }));
        expect(full).toContain('discover-controls');
        expect(full.match(/class="tile"/g)).toHaveLength(catalogFixtures.length);
        const none = renderToStaticMarkup(React.createElement(DiscoverContent, { open: noop, retry: noop, load: { status: 'ready', data: [] } }));
        expect(none).not.toContain('discover-controls');
        expect(none).not.toContain('class="shelf-row"');
    });
    it('renders My games tiles for game ids without bundled art or a known badge', async () => {
        const { MyGamesContent } = await modules(real);
        const unknown = { ...catalogFixtures[0]!, state: 'installed' as const, games: ['unknown-game'] as unknown as typeof catalogFixtures[0]['games'] };
        const html = renderToStaticMarkup(React.createElement(MyGamesContent, { open: noop, retry: noop,
            load: { status: 'ready', data: { catalog: [unknown], games: [{ id: 'rainbow-six-siege', title: 'Rainbow Six Siege', source: 'Steam', version: 'not measured', note: '', policy: 'mods-off' }] } } }));
        expect(html).toContain('<span class="gicon" aria-hidden="true">RA</span>');
        expect(html).toContain('<span class="gicon" aria-hidden="true">SK</span>');
        expect(html).toContain('Mods off');
    });
    it('renders only supplied detected games and installed entries in My games, with their state', async () => {
        const { MyGamesContent } = await modules(real);
        const html = renderToStaticMarkup(React.createElement(MyGamesContent, { open: noop, retry: noop,
            load: { status: 'ready', data: { catalog: [{ ...catalogFixtures[0]!, state: 'installed' }, { ...catalogFixtures[0]!, id: 'drifted', displayTitle: 'Drifted', state: 'drift-blocked' }],
                games: [{ id: 'skyrim', title: 'Detected Skyrim', source: 'Steam', version: 'Measured version', note: 'Measured inventory', policy: 'allowed' }] } } }));
        expect(html).toContain('My games</h1>');
        expect(html).toContain('SkyCraft');
        expect(html).toContain('Detected Skyrim');
        expect(html).toContain('Measured inventory');
        expect(html).toContain('Game updated · review needed');
        expect(html).not.toContain('Half-Life');
        expect(html).not.toContain('Friends');
        expect(html).not.toContain('btn-play');
    });
    it('shows a Jump back in hero with one primary button and a Your games shelf on Home', async () => {
        const { HomeContent } = await modules(real);
        const installed = { ...catalogFixtures[0]!, state: 'installed' as const, lastPlayedAt: '2026-10-05T12:00:00Z' };
        const bo2 = catalogFixtures.find(pkg => pkg.id === 'bo2rust')!;
        const html = renderToStaticMarkup(React.createElement(HomeContent, { open: noop, retry: noop, online: 2, together: noop, discover: noop,
            load: { status: 'ready', data: [bo2, installed] } }));
        expect(html).toContain('Jump back in');
        expect(html).toContain('SkyCraft</h1>');
        expect(html.match(/btn-play/g)).toHaveLength(1);
        expect(html).toContain('aria-label="Your games"');
        expect(html).toContain(bo2.displayTitle);
        expect(html).toContain('2 friends online.');
    });
});
