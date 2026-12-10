import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { catalogFixtures } from '../src/api/fixtures';
import { MockApi } from '../src/api/mock';
import { remember } from '../src/api/cache';
import { emptyPortStatus, examplePrepared, exampleOutputs, PORT_ID } from '../src/api/ports';
import type { LauncherPackage, PortScenario, PortStatus } from '../src/api/types';
import { EntryTile, entryState, tileState, type PortTileStatus } from '../src/components/EntryTile';
import { HomeContent, yourGames } from '../src/screens/HomeScreen';
import { DiscoverContent, DiscoverHero, MyGames, MyGamesContent, isInstalled, jumpBackIn, shownAction } from '../src/screens/CatalogScreens';

// PC 1 (2026-11-30): My games said "Open Black Ops II · Rust port, Needs setup" while BO2Rust ran in a
// friend's lobby. Its catalog card is always `fresh`; the tile now reads the port's own status.
const bo2 = catalogFixtures.find(pkg => pkg.id === PORT_ID)!;
const noop = () => {};
const ready = (): PortStatus => ({
    ...emptyPortStatus(),
    content: { gameDir: 'C:\\Games\\BO2', missing: [] },
    runtime: { ...emptyPortStatus().runtime, built: true, approved: true, outputs: exampleOutputs },
    prepared: examplePrepared(),
});
/** A lobby host whose window moved into a friend's lobby (SD13), as on PC 1. */
const inFriendsLobby = (): PortStatus => ({
    ...ready(),
    session: { running: true, id: 'example-session-2', kind: 'host', address: '192.168.1.20:52144', join: null, connection: { state: 'remote', server: '192.168.1.30:52144', player: 2 } },
});
const label = (pkg: LauncherPackage, port?: PortTileStatus) => `aria-label="Open ${pkg.displayTitle}, ${tileState(pkg, port).label}"`;

describe('BO2Rust tile state', () => {
    it.each([
        ['in a friend\'s lobby', inFriendsLobby(), 'Playing', 'ok'],
        ['ready and idle', ready(), 'Ready to play', 'ok'],
        ['files missing', emptyPortStatus(), 'Needs setup', 'plain'],
        ['built but not approved', { ...ready(), runtime: { ...ready().runtime, approved: false } }, 'Needs setup', 'plain'],
        ['no prepared folder', { ...ready(), prepared: { ...ready().prepared, imported: false } }, 'Needs setup', 'plain'],
        ['still reading', 'loading', 'Checking…', 'plain'],
        ['read failed', 'unknown', 'Open to check', 'plain'],
    ] as const)('%s: %s', (_name, port, text, tone) => {
        expect(tileState(bo2, port)).toEqual({ label: text, tone });
        expect(renderToStaticMarkup(React.createElement(EntryTile, { pkg: bo2, open: noop, port }))).toContain(`aria-label="Open Black Ops II · Rust port, ${text}"`);
    });
    it.each([
        ['missing-files', 'Needs setup'], ['approval', 'Needs setup'], ['prepared-missing', 'Needs setup'],
        ['ready', 'Ready to play'], ['running', 'Playing'], ['hosting', 'Playing'],
    ] as const)('mock scenario %s reads %s', async (scenario: PortScenario, text) => {
        const api = new MockApi(0);
        api.setPortScenario(scenario);
        expect(tileState(bo2, await api.getPortStatus(PORT_ID)).label).toBe(text);
    });
    it('keeps a policy block or a missing game ahead of the port status', () => {
        const blocked = { ...bo2, trust: 'Blocked' as const };
        expect(tileState(blocked, inFriendsLobby()).label).toBe('Blocked');
        const gone = { ...bo2, gamePresent: false };
        expect(tileState(gone, ready()).label).toBe('Needs Black Ops II');
    });
    it('leaves other ports and mods, and a tile given no port status, as before', () => {
        for (const pkg of catalogFixtures.filter(pkg => pkg.id !== PORT_ID))
            expect(tileState(pkg, inFriendsLobby())).toEqual(entryState(pkg));
        expect(tileState(bo2)).toEqual(entryState(bo2));
        expect(renderToStaticMarkup(React.createElement(EntryTile, { pkg: bo2, open: noop }))).toContain(`aria-label="Open Black Ops II · Rust port, ${entryState(bo2).label}"`);
    });
});

describe('screens pass the port status to the BO2Rust tile', () => {
    const others = catalogFixtures.filter(pkg => pkg.id !== PORT_ID);
    it('My games, Home and Discover say Playing while it runs', () => {
        const port = inFriendsLobby();
        const games = renderToStaticMarkup(React.createElement(MyGamesContent, { open: noop, retry: noop, port, load: { status: 'ready', data: { catalog: [bo2], games: [] } } }));
        const home = renderToStaticMarkup(React.createElement(HomeContent, { open: noop, retry: noop, online: null, together: noop, discover: noop, port, load: { status: 'ready', data: [catalogFixtures[0]!, bo2] } }));
        const discover = renderToStaticMarkup(React.createElement(DiscoverContent, { open: noop, retry: noop, port, load: { status: 'ready', data: [catalogFixtures[0]!, bo2] } }));
        for (const html of [games, discover]) {
            expect(html).toContain('aria-label="Open Black Ops II · Rust port, Playing"');
            expect(html).not.toContain('Rust port, Needs setup');
        }
        // Home: a running BO2Rust is the "Jump back in" card (My games, 2026-11-30), not a Needs setup tile.
        expect(home).toContain('Jump back in');
        expect(home).not.toContain('Rust port, Needs setup');
        // Every other tile keeps its own state.
        const all = renderToStaticMarkup(React.createElement(DiscoverContent, { open: noop, retry: noop, port, load: { status: 'ready', data: catalogFixtures } }));
        for (const pkg of others) expect(all).toContain(label(pkg));
    });
    it('My games reads the shared port status: Checking… until it arrives, then its state', () => {
        const api = new MockApi(0);
        remember(api, 'library', { catalog: [bo2], games: [] });
        const render = () => renderToStaticMarkup(React.createElement(MyGames, {
            api, revision: 0, open: noop,
            setupFilter: 'all', setSetupFilter: noop, platformFilter: 'all', setPlatformFilter: noop,
        }));
        expect(render()).toContain('aria-label="Open Black Ops II · Rust port, Checking…"');
        remember(api, 'port-tile', inFriendsLobby());
        expect(render()).toContain('aria-label="Open Black Ops II · Rust port, Playing"');
        remember(api, 'port-tile', ready());
        expect(render()).toContain('aria-label="Open Black Ops II · Rust port, Ready to play"');
    });
});

// Three-machine test, 2026-11-30: My games listed a running BO2Rust under "Ready to set up" and Home's
// "Jump back in" card offered "Set up": both read the catalog card (always `fresh` for a port).
describe('My games and Home group BO2Rust by its port status', () => {
    const skycraft = catalogFixtures.find(pkg => pkg.id === 'skycraft')!;
    const shelves = (port?: PortTileStatus) => {
        const html = renderToStaticMarkup(React.createElement(MyGamesContent, { open: noop, retry: noop, port, load: { status: 'ready', data: { catalog: [skycraft, bo2], games: [] } } }));
        const installed = html.slice(html.indexOf('aria-label="Installed"'), html.indexOf('aria-label="Games on this PC"'));
        const setUp = html.includes('aria-label="Ready to set up"') ? html.slice(html.indexOf('aria-label="Ready to set up"'), html.indexOf('aria-label="Games on this PC"')) : '';
        return { installed: installed.slice(0, setUp ? installed.indexOf('aria-label="Ready to set up"') : undefined), setUp };
    };
    it.each([
        ['running', inFriendsLobby(), 'Playing'],
        ['every step done', ready(), 'Ready to play'],
    ] as const)('%s: under Installed, not Ready to set up', (_name, port, state) => {
        const { installed, setUp } = shelves(port);
        expect(installed).toContain(`Rust port, ${state}"`);
        expect(setUp).not.toContain('Black Ops II');
        expect(isInstalled(bo2, port)).toBe(true);
    });
    it('negative controls: steps left, still reading, or no status keep it under Ready to set up', () => {
        for (const port of [emptyPortStatus(), 'loading', 'unknown', undefined] as const) {
            const { installed, setUp } = shelves(port);
            expect(setUp).toContain('Black Ops II');
            expect(installed).not.toContain('Black Ops II');
            expect(isInstalled(bo2, port)).toBe(false);
        }
        // Every other entry keeps its ledger state.
        expect(isInstalled(skycraft, inFriendsLobby())).toBe(isInstalled(skycraft));
    });
    it('Home: a running BO2Rust is the Jump back in card with Playing; ready reads Play; otherwise the catalog as before', () => {
        expect(jumpBackIn([skycraft, bo2], inFriendsLobby())?.id).toBe(PORT_ID);
        expect(shownAction(bo2, inFriendsLobby())).toEqual({ kind: 'playing' });
        expect(shownAction(bo2, ready())).toEqual({ kind: 'play' });
        expect(shownAction(bo2, emptyPortStatus()).kind).toBe('setup');
        expect(shownAction(bo2, 'loading')).toEqual(shownAction(bo2));
        expect(shownAction({ ...bo2, gamePresent: false }, inFriendsLobby()).kind).toBe('get-game');
        const hero = renderToStaticMarkup(React.createElement(DiscoverHero, { pkg: bo2, open: noop, eyebrow: 'Jump back in', port: inFriendsLobby() }));
        expect(hero).toContain('>Playing</button>');
        expect(hero).not.toContain('aria-label="Setup steps"');
        const readyHero = renderToStaticMarkup(React.createElement(DiscoverHero, { pkg: bo2, open: noop, port: ready() }));
        expect(readyHero).toContain('>Play</button>');
        expect(renderToStaticMarkup(React.createElement(DiscoverHero, { pkg: bo2, open: noop }))).toContain('aria-label="Setup steps"');
        const home = renderToStaticMarkup(React.createElement(HomeContent, { open: noop, retry: noop, online: null, together: noop, discover: noop, port: inFriendsLobby(), load: { status: 'ready', data: [skycraft, bo2] } }));
        expect(home).toContain('Jump back in'); expect(home).toContain('>Playing</button>');
        // Your games: BO2Rust leaves the shelf for the card; with no status the catalog order stands.
        expect(yourGames([skycraft, bo2], PORT_ID, inFriendsLobby()).map(pkg => pkg.id)).toEqual(['skycraft']);
        expect(jumpBackIn([skycraft, bo2])?.id).toBe(jumpBackIn([skycraft, bo2], 'loading')?.id);
    });
});
