import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { catalogFixtures } from '../src/api/fixtures';
import { MockApi } from '../src/api/mock';
import { primaryAction } from '../src/api/policy';
import type { Scenario } from '../src/api/types';
import { DiscoverHero, discoverCards, discoverCounts, discoverFilters, discoverMatches, heroLabel, jumpBackIn, sortPackages } from '../src/screens/CatalogScreens';
import { yourGames } from '../src/screens/HomeScreen';
import { entryState, EntryTile } from '../src/components/EntryTile';

describe('Discover selection', () => {
    it('hides only the package serving as the hero', () => {
        expect(discoverCards(catalogFixtures, 'skycraft', '', 'All', 'added')).toHaveLength(7);
        expect(discoverCards(catalogFixtures, 'skycraft', '', 'All', 'added').some(pkg => pkg.featured)).toBe(false);
        expect(discoverCards(catalogFixtures, undefined, '', 'All', 'added')).toHaveLength(8);
    });
    it.each(['', 'MINECRAFT', 'you', 'Rust port', 'missing query'])('counts match every visible filter after search: %s', search => {
        const counts = discoverCounts(catalogFixtures, 'skycraft', search);
        for (const filter of discoverFilters)
            expect(counts[filter]).toBe(discoverCards(catalogFixtures, 'skycraft', search, filter, 'added').length);
    });
    it('Ready to play includes only one-click play actions', () => {
        const result = discoverCards(catalogFixtures, 'skycraft', '', 'Ready to play', 'added');
        expect(result.map(pkg => pkg.id)).toEqual(['ror2l', 'hl2rs']);
        expect(result.every(pkg => primaryAction(pkg).kind === 'play')).toBe(true);
    });
    it.each(['fresh', 'manual-needed', 'installed', 'playing', 'drift', 'game-missing', 'install-failed', 'game-running', 'recovered'] as const)('counts remain accurate in %s', async scenario => {
        const api = new MockApi(0);
        api.setScenario(scenario, 'normal');
        const catalog = await api.listCatalog();
        const featured = catalog.find(pkg => pkg.featured)?.id;
        for (const query of ['', 'Minecraft', 'YOU']) {
            const counts = discoverCounts(catalog, featured, query);
            for (const filter of discoverFilters)
                expect(counts[filter]).toBe(discoverCards(catalog, featured, query, filter, 'name').length);
        }
    });
    it.each([
        ['falloutcraft', 'ZEYVU'], ['hl2rs', 'HL2-RS'], ['skateas', 'GTA San Andreas'],
        ['skycraft', 'skyrim special edition'], ['ror2l', 'risk of rain 2'],
        ['hl2rs', 'Half-Life 2 · Rust port'], ['falloutcraft', 'FalloutCraft'],
    ])('search matches title, author, repo or game: %s / %s', (id, query) => {
        expect(discoverMatches(catalogFixtures.find(pkg => pkg.id === id)!, query)).toBe(true);
    });
    it('sorts added dates, names and play dates without mutating input', () => {
        const packages = ['Zebra', 'Alpha', 'Beta'].map((displayTitle, i) => ({ ...catalogFixtures[0]!, id: String(i), displayTitle, addedAt: `2026-10-0${i + 1}T12:00:00Z`, lastPlayedAt: i ? `2026-10-0${4 - i}T12:00:00Z` : null }));
        expect(sortPackages(packages, 'added').map(pkg => pkg.id)).toEqual(['2', '1', '0']);
        expect(sortPackages(packages, 'name').map(pkg => pkg.id)).toEqual(['1', '2', '0']);
        expect(sortPackages(packages, 'played').map(pkg => pkg.id)).toEqual(['1', '2', '0']);
        expect(packages.map(pkg => pkg.id)).toEqual(['0', '1', '2']);
    });
    it.each(['added', 'name', 'played'] as const)('keeps stable ties for %s', sort => {
        const packages = [0, 1, 2].map(id => ({ ...catalogFixtures[0]!, id: String(id) }));
        expect(sortPackages(packages, sort).map(pkg => pkg.id)).toEqual(['0', '1', '2']);
    });
});

describe('hero policy and markup', () => {
    it.each([
        ['fresh', 'setup', 'Set up &amp; play'], ['manual-needed', 'setup', 'Set up &amp; play'],
        ['installed', 'play', 'Play'], ['playing', 'playing', 'Playing'],
        ['drift', 'blocked', 'Launch blocked'], ['game-missing', 'get-game', 'Get Skyrim Special Edition'],
        ['install-failed', 'setup', 'Set up &amp; play'], ['game-running', 'playing', 'Playing'],
        ['recovered', 'play', 'Play'],
    ] as const)('%s uses %s with matching label and steps', async (scenario: Scenario, kind, label) => {
        const api = new MockApi(0);
        api.setScenario(scenario, 'normal');
        const pkg = await api.getPackage('skycraft');
        const action = primaryAction(pkg);
        expect(action.kind).toBe(kind);
        expect(heroLabel(action).replace('&', '&amp;')).toBe(label);
        const html = renderToStaticMarkup(React.createElement(DiscoverHero, { pkg, open: () => {} }));
        expect(html).toContain(`>${label}</button>`);
        expect(html).toContain(pkg.readiness);
        expect(html).toContain('aria-hidden="true"');
        expect(html).not.toContain('Two worlds. One game.');
        if (action.kind === 'setup') {
            expect(html).toContain('<ol class="hero-steps"');
            for (const step of action.steps) expect(html).toContain(`<li>${step}</li>`);
        } else expect(html).not.toContain('hero-steps');
        if (action.kind === 'blocked') {
            expect(html).toContain(action.reason);
            expect(html).toContain('aria-describedby="hero-blocked-reason"');
        }
        expect(html.includes('disabled=""')).toBe(kind === 'blocked' || kind === 'playing');
    });
    it('uses the featured display title and actual kind, multiplayer and maturity', () => {
        const pkg = { ...catalogFixtures[1]!, displayTitle: 'Featured port', featured: true, multiplayer: false };
        const html = renderToStaticMarkup(React.createElement(DiscoverHero, { pkg, open: () => {} }));
        expect(html).toContain('Featured port</h1>');
        expect(html).toContain('Native port');
        expect(html).toContain('Prototype');
        expect(html).not.toContain('Multiplayer');
    });
});

// Home replaces the old rail panels "Continue playing" and "Recently added" (hub redesign HX4).
describe('Home selection and tiles', () => {
    const installed = (id: string, lastPlayedAt: string | null) => ({ ...catalogFixtures.find(pkg => pkg.id === id)!, state: 'installed' as const, lastPlayedAt });
    it('jumps back in to the most recently played installed entry, then any installed, then the featured one', () => {
        expect(jumpBackIn([installed('hl2rs', '2026-10-01T12:00:00Z'), installed('ror2l', '2026-10-03T12:00:00Z'), catalogFixtures[0]!])?.id).toBe('ror2l');
        expect(jumpBackIn([catalogFixtures[0]!, installed('dide', null)])?.id).toBe('dide');
        expect(jumpBackIn(catalogFixtures.map(pkg => ({ ...pkg, state: 'fresh' as const })))?.id).toBe('skycraft');
        expect(jumpBackIn([])).toBeUndefined();
    });
    it('lists installed entries first in Your games and never repeats the hero', () => {
        const list = yourGames(catalogFixtures, 'skycraft');
        expect(list.some(pkg => pkg.id === 'skycraft')).toBe(false);
        expect(list).toHaveLength(catalogFixtures.length - 1);
        expect(list.slice(0, 2).map(pkg => pkg.id).sort()).toEqual(['hl2rs', 'ror2l']);
    });
    it.each([
        ['fresh', 'Needs setup'], ['installed', 'Ready to play'], ['playing', 'Playing'],
        ['drift', 'Game updated · review needed'], ['game-missing', 'Needs Skyrim Special Edition'],
    ] as const)('names the %s state in plain words: %s', async (scenario: Scenario, label) => {
        const api = new MockApi(0);
        api.setScenario(scenario, 'normal');
        const pkg = await api.getPackage('skycraft');
        expect(entryState(pkg).label).toBe(label);
        const html = renderToStaticMarkup(React.createElement(EntryTile, { pkg, open: () => {} }));
        expect(html).toContain(`aria-label="Open SkyCraft, ${label}"`);
        expect(html.match(/<button /g)).toHaveLength(1);
        expect(html).not.toContain('btn-play');
    });
});
