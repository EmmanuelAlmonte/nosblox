import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { LauncherApi } from '../src/api/types';
import { backTarget, goBack, goTo, navPages, openPackage, openPage, pageFromName, pageNames, railSection, startRoute } from '../src/router';
import { mockOnlineCount, onlineCount, onlineLabel, pendingInvites } from '../src/components/railSocial';
import { applyTheme, readTheme, writeTheme, THEME_KEY } from '../src/theme/theme';
import appSource from '../src/App.tsx?raw';

// Hub redesign HX4: the left rail, its pages and where Back goes.
const noop = () => {};
const api = {} as LauncherApi; // Static markup runs no effect, so no API call is made.
const originalWindow = Object.getOwnPropertyDescriptor(globalThis, 'window');
async function modules(real: boolean) {
    vi.resetModules();
    vi.stubGlobal('window', real ? { __TAURI__: {} } : {});
    return { ...await import('../src/App'), ...await import('../src/components/NavRail'), ...await import('../src/features') };
}
afterEach(() => {
    vi.unstubAllGlobals();
    if (originalWindow) Object.defineProperty(globalThis, 'window', originalWindow);
    else Reflect.deleteProperty(globalThis, 'window');
    vi.resetModules();
});
const summary = { online: null, invites: 0 };

describe('routes and Back', () => {
    it('starts on Home and maps the old page names', () => {
        expect(startRoute()).toEqual({ page: 'home', packageId: 'skycraft', autoPlay: false, flow: null, trail: [] });
        expect(pageFromName('library')).toBe('games');
        expect(pageFromName('settings')).toBe('profile');
        for (const page of [...navPages, 'package', 'how-checks', 'create']) expect(pageFromName(page)).toBe(page);
        for (const name of [null, '', 'toString', '__proto__', 'admin']) expect(pageFromName(name)).toBeNull();
    });
    it.each(navPages)('returns from a game opened on %s to that page, not always Discover', from => {
        const opened = openPackage(goTo(startRoute(), from), 'bo2rust', true);
        expect(opened).toMatchObject({ page: 'package', packageId: 'bo2rust', autoPlay: true });
        expect(backTarget(opened)).toBe(from);
        expect(pageNames[backTarget(opened)]).toBe(pageNames[from]);
        const back = goBack(opened);
        expect(back).toMatchObject({ page: from, autoPlay: false, trail: [] });
    });
    it('replaces a game page opened from another game page, so Back skips the first game', () => {
        const first = openPackage(goTo(startRoute(), 'games'), 'skycraft');
        const second = openPackage(first, 'bo2rust');
        expect(second.trail).toEqual(['games']);
        expect(goBack(second).page).toBe('games');
    });
    it('returns from How checks work to the page that opened it, then further back', () => {
        const game = openPackage(goTo(startRoute(), 'discover'), 'skycraft');
        const how = openPage(game, 'how-checks');
        expect(how.trail).toEqual(['discover', 'package']);
        expect(goBack(how)).toMatchObject({ page: 'package', packageId: 'skycraft' });
        expect(goBack(goBack(how)).page).toBe('discover');
        expect(openPage(how, 'how-checks')).toBe(how);
    });
    it('goes Home when there is nothing to go back to, and a rail choice starts a new trail', () => {
        expect(goBack(startRoute('package')).page).toBe('home');
        expect(goBack(goBack(startRoute('package'))).page).toBe('home');
        const deep = openPage(openPackage(startRoute(), 'skycraft'), 'how-checks');
        expect(goTo(deep, 'profile')).toMatchObject({ page: 'profile', trail: [] });
    });
    it('bounds the trail', () => {
        let route = startRoute();
        for (let i = 0; i < 50; i++) route = openPage(route, i % 2 ? 'how-checks' : 'discover');
        expect(route.trail.length).toBeLessThanOrEqual(20);
    });
    it('highlights the rail page a game page was opened from', () => {
        expect(railSection(startRoute('games'))).toBe('games');
        expect(railSection(openPackage(goTo(startRoute(), 'together'), 'skycraft'))).toBe('together');
        expect(railSection(openPage(openPackage(goTo(startRoute(), 'discover'), 'skycraft'), 'how-checks'))).toBe('discover');
        expect(railSection({ ...startRoute('create'), trail: [] })).toBeNull();
    });
});

describe.each([true, false])('rail markup: Tauri=%s', real => {
    it('has one Main navigation with a button for every page and the current one marked', async () => {
        const { NavRail } = await modules(real);
        for (const page of navPages) {
            const html = renderToStaticMarkup(React.createElement(NavRail, { page, section: page, navigate: noop, summary, mockLabel: 'Mock data' }));
            expect(html.match(/<nav /g)).toHaveLength(1);
            expect(html).toContain('aria-label="Main"');
            for (const other of navPages) expect(html).toContain(`<span class="nav-label">${pageNames[other]}</span>`);
            expect(html.match(/aria-current="page"/g)).toHaveLength(1);
            expect(html).toMatch(new RegExp(`aria-current="page"[^>]*>(<svg[\\s\\S]*?</svg>)<span class="nav-label">${pageNames[page]}<`));
        }
    });
    it('marks the origin of a game page as the current section, not as the page', async () => {
        const { NavRail } = await modules(real);
        const html = renderToStaticMarkup(React.createElement(NavRail, { page: 'package', section: 'games', navigate: noop, summary, mockLabel: 'Mock data' }));
        expect(html).not.toContain('aria-current="page"');
        expect(html.match(/aria-current="true"/g)).toHaveLength(1);
        expect(html).toMatch(/aria-current="true"[^>]*>(<svg[\s\S]*?<\/svg>)<span class="nav-label">My games</);
    });
    it('calls navigate with each rail page', async () => {
        const { NavRail } = await modules(real);
        const navigate = vi.fn();
        const tree = NavRail({ page: 'home', section: 'home', navigate, summary, mockLabel: '' });
        const buttons: React.ReactElement<{ onClick?: () => void; className?: string }>[] = [];
        const walk = (node: unknown) => { if (Array.isArray(node)) node.forEach(walk); else if (React.isValidElement<{ children?: unknown; onClick?: () => void; className?: string }>(node)) { if (node.type === 'button' && node.props.className === 'nav-item') buttons.push(node); walk(node.props.children); } };
        walk(tree);
        buttons.forEach(button => button.props.onClick?.());
        expect(navigate.mock.calls.map(([page]) => page)).toEqual(real ? ['home', 'games', 'discover', 'together', 'profile'] : ['home', 'games', 'discover', 'together', 'create', 'profile']);
    });
    it('shows friends online and waiting invites, and nothing when the count is unknown', async () => {
        const { NavRail } = await modules(real);
        const html = (online: number | null, invites = 0) => renderToStaticMarkup(React.createElement(NavRail, { page: 'home', section: 'home', navigate: noop, summary: { online, invites }, mockLabel: 'Mock data' }));
        expect(html(null)).not.toContain('rail-friends');
        expect(html(0)).toContain('No friends online');
        expect(html(3)).toContain('3 friends online');
        expect(html(0, 2)).toContain('<span class="visually-hidden">, 2 invites waiting</span>');
        expect(html(0)).not.toContain('nav-count');
        expect(html(0).includes('Mock data')).toBe(!real);
    });
});

describe.each([true, false])('app shell: Tauri=%s', real => {
    const render = async (page: string) => {
        const { App } = await modules(real);
        return renderToStaticMarkup(React.createElement(App, { api, scenarios: { setScenario: noop }, initial: { page: page as never, packageId: 'skycraft', scenario: 'fresh', review: 'normal', modal: null } }));
    };
    it.each([
        ['home', 'class="home"'], ['games', 'class="my-games"'], ['discover', 'class="discover"'],
        ['together', 'class="play-together"'], ['profile', 'class="profile"'],
    ])('reaches %s from the rail', async (page, marker) => {
        const html = await render(page);
        expect(html).toContain(marker);
        expect(html).toContain('aria-label="Main"');
        expect(html).toContain('<main id="stage"');
        expect(html.indexOf('class="nav-rail"')).toBeLessThan(html.indexOf('<main id="stage"'));
    });
    it('falls back to Home for the mock-only Create page in the desktop app', async () => {
        const html = await render('create');
        expect(html.includes('class="home"')).toBe(real);
    });
    it('keeps the lab banner and the signer approval banner in the shell, outside the page', () => {
        expect(appSource).toContain('\n    <LabBanner api={api}/>\n    <SignerApprovalBanner/>\n');
        expect(appSource.indexOf('<LabBanner ')).toBeGreaterThan(appSource.indexOf('<div className="shell-main">'));
        expect(appSource.indexOf('<LabBanner ')).toBeLessThan(appSource.indexOf('<main id="stage"'));
        expect(appSource).toMatch(/<ErrorBoundary key=\{`\$\{page\}-\$\{packageId\}`\} scope="screen">/);
    });
    it('gives the game page a Back button named after where it came from', () => {
        expect(appSource).toContain('back={back} backLabel={pageNames[backTarget(route)]}');
        expect(appSource).toContain("{page === 'how-checks' && <HowChecksScreen onBack={back}/>}");
    });
});

describe('rail summary counts', () => {
    const now = 1_800_000_000_000;
    const seconds = now / 1000;
    it('counts online friends whose presence has not expired', () => {
        const entry = (state: 'online' | 'offline' | 'unknown', expiresAt = seconds + 60) => ({ npub: 'n', state, packageId: null, packageTitle: null, sentAt: seconds - 10, expiresAt });
        expect(onlineCount({ contacts: [entry('online'), entry('online'), entry('offline'), entry('unknown'), entry('online', seconds - 1)] }, now)).toBe(2);
        expect(mockOnlineCount([{ presence: 'online' }, { presence: 'online' }, { presence: 'offline' }, { presence: 'unknown' }])).toBe(2);
    });
    it('does not count online status with unusable publication or expiry times', () => {
        const entry = { npub: 'n', state: 'online' as const, packageId: null, packageTitle: null, sentAt: seconds - 10, expiresAt: seconds + 60 };
        expect(onlineCount({ contacts: [entry, { ...entry, sentAt: 0 }, { ...entry, expiresAt: Infinity },
            { ...entry, sentAt: seconds + 61 }] }, now)).toBe(1);
    });
    it('counts only pending invites that have not expired', () => {
        const invite = (state: string, expiresAt = seconds + 60) => ({ state: { state }, expiresAt }) as never;
        expect(pendingInvites({ received: [invite('pending'), invite('pending', seconds - 1), invite('accepted'), invite('declined')] }, now)).toBe(1);
    });
    it('says the count in plain words', () => {
        expect([0, 1, 2].map(onlineLabel)).toEqual(['No friends online', '1 friend online', '2 friends online']);
    });
});

describe('theme choice', () => {
    it('reads System when storage is missing, empty, unknown or throws', () => {
        vi.stubGlobal('localStorage', undefined);
        expect(readTheme()).toBe('system');
        vi.stubGlobal('localStorage', { getItem: () => 'blue' });
        expect(readTheme()).toBe('system');
        vi.stubGlobal('localStorage', { getItem: () => { throw new Error('blocked'); } });
        expect(readTheme()).toBe('system');
    });
    it('saves Dark and Light, removes the key for System, and reports a failed save', () => {
        const store = new Map<string, string>();
        vi.stubGlobal('localStorage', { getItem: (key: string) => store.get(key) ?? null, setItem: (key: string, value: string) => store.set(key, value), removeItem: (key: string) => store.delete(key) });
        expect(writeTheme('light')).toBe(true);
        expect(readTheme()).toBe('light');
        expect(writeTheme('dark')).toBe(true);
        expect(store.get(THEME_KEY)).toBe('dark');
        expect(writeTheme('system')).toBe(true);
        expect(store.has(THEME_KEY)).toBe(false);
        vi.stubGlobal('localStorage', { setItem: () => { throw new Error('full'); }, removeItem: () => { throw new Error('full'); } });
        expect(writeTheme('light')).toBe(false);
    });
    it('sets data-theme for Dark and Light and removes it for System', () => {
        const root = { dataset: {} as DOMStringMap };
        applyTheme('light', root);
        expect(root.dataset.theme).toBe('light');
        applyTheme('dark', root);
        expect(root.dataset.theme).toBe('dark');
        applyTheme('system', root);
        expect(root.dataset.theme).toBeUndefined();
        expect(() => applyTheme('dark', null)).not.toThrow();
        expect(() => applyTheme('dark', {})).not.toThrow();
    });
});

// Replaces the old header relay-count label: Profile > Advanced says how many relays are in use.
describe('Profile advanced section', () => {
    it('says the relay count for zero, one and many', async () => {
        const { relayCount } = await import('../src/components/SocialSettings');
        expect(relayCount(0)).toBe('No relays yet.');
        expect(relayCount(1)).toBe('You use 1 relay.');
        expect(relayCount(3)).toBe('You use 3 relays.');
    });
    it('keeps relays and the npub under Advanced', async () => {
        const source = (await import('../src/components/SocialSettings.tsx?raw')).default;
        expect(source).toMatch(/<details className="profile-advanced"><summary>Advanced: relays<\/summary>[\s\S]*?<RelaysPanel [\s\S]*?<\/details>/);
        expect(source).toMatch(/<details className="identity-advanced"><summary>Advanced: your public key \(npub\)<\/summary><div className="social-key">/);
    });
});
