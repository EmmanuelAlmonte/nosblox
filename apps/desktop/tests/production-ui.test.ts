import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { LauncherApi } from '../src/api/types';
import { catalogFixtures, defaultSettings } from '../src/api/fixtures';
import indexHtml from '../index.html?raw';
import headerSource from '../src/components/Header.tsx?raw';

const noop = () => {};
const api = {} as LauncherApi; // Static presentation never invokes an API or mutates an installation.
const originalWindow = Object.getOwnPropertyDescriptor(globalThis, 'window');
async function modules(real: boolean) {
    vi.resetModules();
    vi.stubGlobal('window', real ? { __TAURI__: {} } : {});
    return {
        ...await import('../src/App'),
        ...await import('../src/components/Header'),
        ...await import('../src/components/Sidebar'),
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
describe('zap tips leave the mock payment preview off in the desktop app', () => {
    const header = (Header: Awaited<ReturnType<typeof modules>>['Header']) => renderToStaticMarkup(React.createElement(Header, {
        page: 'discover', navigate: noop, mockLabel: 'Mock data', openScenarios: noop,
        profile: { status: 'ready', data: { displayName: 'Emma', avatarInitial: 'E', npub: 'example' } },
        settings: { status: 'ready', data: defaultSettings },
    }));
    it('has no "Tip payments" entry in the Header and renders no dialog for modal "tip" while zapTips is true', async () => {
        const { App, Header, features, reviewShortcut } = await modules(true);
        expect(features.zapTips).toBe(true);
        expect(features.tips).toBe(false);
        expect(header(Header)).not.toContain('Tip payments');
        // The account menu is closed in static markup, so the entry's gate is read from the source:
        // one entry, behind the mock-only flag, and nothing in the Header reads the new flag.
        expect(headerSource.match(/tipPaymentsLabel\(settings\)/g)).toHaveLength(1);
        expect(headerSource).toContain('{features.tips && <button role="menuitem" tabIndex={-1} onClick={() => select(() => navigate(\'settings\'))}>{tipPaymentsLabel(settings)}</button>}');
        expect(headerSource).not.toContain('zapTips');
        const html = renderToStaticMarkup(React.createElement(App, {
            api, scenarios: { setScenario: noop }, initial: { page: 'discover', packageId: 'skycraft', scenario: 'fresh', review: 'normal', modal: 'tip' },
        }));
        expect(html).not.toContain('<dialog');
        expect(reviewShortcut({ ctrlKey: true, shiftKey: true, code: 'KeyT' })).toBeNull();
    });
    it('control: the mock keeps its payment preview dialog, with zapTips on too', async () => {
        const { App, features } = await modules(false);
        expect(features.zapTips).toBe(true);
        expect(features.tips).toBe(true);
        const html = renderToStaticMarkup(React.createElement(App, {
            api, scenarios: { setScenario: noop }, initial: { page: 'discover', packageId: 'skycraft', scenario: 'fresh', review: 'normal', modal: 'tip' },
        }));
        expect(html).toContain('<dialog');
    });
});
describe.each([true, false])('production feature boundary: Tauri=%s', real => {
    it('renders only supported header controls in Tauri, preserving the mock header', async () => {
        const { Header, mockMode } = await modules(real);
        expect(mockMode).toBe(!real);
        const html = renderToStaticMarkup(React.createElement(Header, {
            page: 'discover', navigate: noop, mockLabel: 'Mock data', openScenarios: noop,
            profile: { status: 'ready', data: { displayName: 'Emma', avatarInitial: 'E', npub: 'example' } },
            settings: { status: 'ready', data: defaultSettings },
        }));
        expect(html).toContain('nosblox');
        for (const text of ['profile-avatar', 'Emma', 'connection-dot', 'top-right', 'No relays']) expect(html).toContain(text);
        expect(html).toMatch(/>Discover<.*>Library</);
        for (const text of ['>Create<', 'Mock data'])
            expect(html.includes(text), text).toBe(!real);
    });
    it('labels only the mock window title, starting from a plain base title', async () => {
        const { windowTitle } = await modules(real);
        expect(windowTitle()).toBe(real ? 'nosblox' : 'nosblox · Mock data');
        expect(indexHtml).toContain('<title>nosblox</title>');
    });
    it('gates the rail and the example date panels even when rendered directly', async () => {
        const { Sidebar, SidebarPackages } = await modules(real);
        const rail = renderToStaticMarkup(React.createElement(Sidebar, { api, revision: 0, open: noop, notify: noop, showPackages: true }));
        expect(rail.includes('class="rail"')).toBe(true);
        expect(rail.includes('Friends')).toBe(true);
        const panels = renderToStaticMarkup(React.createElement(SidebarPackages, { catalog: catalogFixtures, open: noop }));
        for (const text of ['Continue playing', 'Recently added', 'Last played Oct'])
            expect(panels.includes(text)).toBe(!real);
    });
    it.each(['tip', 'invite'] as const)('gates the %s dialog and keeps the mock entry', async modal => {
        const { App, reviewShortcut } = await modules(real);
        const html = renderToStaticMarkup(React.createElement(App, {
            api, scenarios: { setScenario: noop }, initial: { page: 'discover', packageId: 'skycraft', scenario: 'fresh', review: 'normal', modal },
        }));
        expect(html.includes('<dialog')).toBe(modal === 'invite' || !real);
        expect(html.includes('Mock data')).toBe(!real);
        expect(html.includes('Game sidebar')).toBe(true);
        expect(html.includes('layout-full')).toBe(false);
        expect(html).not.toContain('>Settings<');
        expect(reviewShortcut({ ctrlKey: true, shiftKey: true, code: 'KeyT' })).toBe(real ? null : 'tip');
        expect(reviewShortcut({ ctrlKey: true, shiftKey: true, code: 'KeyD' })).toBe(real ? null : 'dev');
        expect(reviewShortcut({ ctrlKey: false, shiftKey: true, code: 'KeyT' })).toBeNull();
    });
    it('opens Settings in both modes and rejects the mock Create production route', async () => {
        const { App, Create, SettingsScreen } = await modules(real);
        expect(renderToStaticMarkup(React.createElement(Create, { api, revision: 0 })).includes('<section')).toBe(!real);
        expect(renderToStaticMarkup(React.createElement(SettingsScreen, { api, revision: 0, saved: noop, notify: noop })).includes('>Settings<')).toBe(true);
        for (const page of ['settings', 'create'] as const) {
            const html = renderToStaticMarkup(React.createElement(App, { api, scenarios: { setScenario: noop },
                initial: { page, packageId: 'skycraft', scenario: 'fresh', review: 'normal', modal: null } }));
            expect(html.includes('class="discover"')).toBe(real && page === 'create');
        }
    });
    it('shows a featured hero alone for a single production package', async () => {
        const { DiscoverContent } = await modules(real);
        const html = renderToStaticMarkup(React.createElement(DiscoverContent, {
            api, open: noop, retry: noop, load: { status: 'ready', data: [catalogFixtures[0]!] },
        }));
        expect(html).toContain('SkyCraft</h1>');
        expect(html).toContain('>Details</button>');
        for (const text of ['All games', 'discover-controls', 'type="search"', 'discover-sort', 'class="grid"'])
            expect(html.includes(text), text).toBe(!real);
    });
    it('renders the grid for two packages without example sidebar panels', async () => {
        const { DiscoverContent } = await modules(real);
        const html = renderToStaticMarkup(React.createElement(DiscoverContent, {
            api, open: noop, retry: noop, load: { status: 'ready', data: catalogFixtures.slice(0, 2) },
        }));
        expect(html).toContain('SkyCraft</h1>');
        expect(html).toContain('All games');
        expect(html).toContain('class="grid"');
        expect(html.match(/class="card package-card"/g)).toHaveLength(1);
        expect(html).not.toContain('sidebar-packages');
        expect(html).not.toContain('Continue playing');
    });
    it('keeps a non-featured single package reachable and avoids empty catalog controls', async () => {
        const { DiscoverContent } = await modules(real);
        for (const data of [[], [catalogFixtures[1]!]]) {
            const html = renderToStaticMarkup(React.createElement(DiscoverContent, { api, open: noop, retry: noop, load: { status: 'ready', data } }));
            expect(html.includes('class="grid"')).toBe(data.length > 0);
            expect(html.includes('All games')).toBe(data.length > 0);
            expect(html).not.toContain('class="feature"');
        }
    });
    it('renders Library rows for game ids without bundled art or a known badge', async () => {
        const { LibraryContent } = await modules(real);
        const unknown = { ...catalogFixtures[0]!, state: 'installed' as const, games: ['unknown-game'] as unknown as typeof catalogFixtures[0]['games'] };
        const html = renderToStaticMarkup(React.createElement(LibraryContent, { open: noop, retry: noop,
            load: { status: 'ready', data: { catalog: [unknown], games: [{ id: 'rainbow-six-siege', title: 'Rainbow Six Siege', source: 'Steam', version: 'not measured', note: '', policy: 'mods-off' }] } } }));
        expect(html).toContain('<span class="gicon" aria-hidden="true">SK</span>');
        expect(html).toContain('<span class="gicon" aria-hidden="true">RA</span>');
    });
    it('renders only supplied detected games and installed packages in Library', async () => {
        const { LibraryContent } = await modules(real);
        const html = renderToStaticMarkup(React.createElement(LibraryContent, { open: noop, retry: noop,
            load: { status: 'ready', data: { catalog: [{ ...catalogFixtures[0]!, state: 'installed' }],
                games: [{ id: 'skyrim', title: 'Detected Skyrim', source: 'Steam', version: 'Measured version', note: 'Measured inventory', policy: 'allowed' }] } } }));
        expect(html).toContain('SkyCraft');
        expect(html).toContain('Detected Skyrim');
        expect(html).toContain('Measured inventory');
        expect(html).not.toContain('Half-Life');
        expect(html).not.toContain('Friends');
    });
});
