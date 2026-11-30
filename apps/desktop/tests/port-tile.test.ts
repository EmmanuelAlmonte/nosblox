import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { catalogFixtures } from '../src/api/fixtures';
import { MockApi } from '../src/api/mock';
import { remember } from '../src/api/cache';
import { emptyPortStatus, examplePrepared, exampleOutputs, PORT_ID } from '../src/api/ports';
import type { LauncherPackage, PortScenario, PortStatus } from '../src/api/types';
import { EntryTile, entryState, tileState, type PortTileStatus } from '../src/components/EntryTile';
import { HomeContent } from '../src/screens/HomeScreen';
import { DiscoverContent, MyGames, MyGamesContent } from '../src/screens/CatalogScreens';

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
        for (const html of [games, home, discover]) {
            expect(html).toContain('aria-label="Open Black Ops II · Rust port, Playing"');
            expect(html).not.toContain('Rust port, Needs setup');
        }
        // Every other tile keeps its own state.
        const all = renderToStaticMarkup(React.createElement(DiscoverContent, { open: noop, retry: noop, port, load: { status: 'ready', data: catalogFixtures } }));
        for (const pkg of others) expect(all).toContain(label(pkg));
    });
    it('My games reads the shared port status: Checking… until it arrives, then its state', () => {
        const api = new MockApi(0);
        remember(api, 'library', { catalog: [bo2], games: [] });
        const render = () => renderToStaticMarkup(React.createElement(MyGames, { api, revision: 0, open: noop }));
        expect(render()).toContain('aria-label="Open Black Ops II · Rust port, Checking…"');
        remember(api, 'port-tile', inFriendsLobby());
        expect(render()).toContain('aria-label="Open Black Ops II · Rust port, Playing"');
        remember(api, 'port-tile', ready());
        expect(render()).toContain('aria-label="Open Black Ops II · Rust port, Ready to play"');
    });
});
