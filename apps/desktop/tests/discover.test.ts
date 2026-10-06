import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { catalogFixtures } from '../src/api/fixtures';
import { MockApi } from '../src/api/mock';
import { primaryAction } from '../src/api/policy';
import type { Scenario } from '../src/api/types';
import { DiscoverHero, discoverCards, discoverCounts, discoverFilters, discoverMatches, heroLabel, sortPackages } from '../src/screens/CatalogScreens';
import { SidebarPackages, sidebarSelection } from '../src/components/Sidebar';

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

describe('sidebar selection and markup', () => {
    it('selects newest played, up to three; hides empty sections', () => {
        expect(sidebarSelection(catalogFixtures, 'played').map(pkg => pkg.id)).toEqual(['hl2rs', 'ror2l']);
        const played = catalogFixtures.map((pkg, i) => ({ ...pkg, lastPlayedAt: `2026-10-0${i + 1}T12:00:00Z` }));
        expect(sidebarSelection(played, 'played').map(pkg => pkg.id)).toEqual(['skateas', 'dide', 'owcraft']);
        expect(renderToStaticMarkup(React.createElement(SidebarPackages, { catalog: [], open: () => {} }))).toBe('');
    });
    it('selects three newest additions without repeating the hero', () => {
        expect(sidebarSelection(catalogFixtures, 'added').map(pkg => pkg.id)).toEqual(['skateas', 'dide', 'owcraft']);
    });
    it('renders one button per row with title, badge and muted information', () => {
        const html = renderToStaticMarkup(React.createElement(SidebarPackages, { catalog: catalogFixtures, open: () => {} }));
        expect(html.match(/<button /g)).toHaveLength(5);
        expect(html).toContain('Continue playing');
        expect(html).toContain('Recently added');
        expect(html).toContain('Half-Life 2 · Rust port');
        expect(html).toContain('Last played Oct 5');
        expect(html).toContain('sidebar-game-badge');
    });
    it.each([['#aaa5bb', '#16141d'], ['#aaa5bb', '#1f1c29'], ['#ecebf3', '#16141d'], ['#f2a65a', '#16141d']])('new small text %s on %s meets AA', (fg, bg) => {
        const luminance = (hex: string) => {
            const rgb = [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16) / 255).map(c => c <= .04045 ? c / 12.92 : ((c + .055) / 1.055) ** 2.4);
            return rgb[0]! * .2126 + rgb[1]! * .7152 + rgb[2]! * .0722;
        };
        const a = luminance(fg), b = luminance(bg);
        expect((Math.max(a, b) + .05) / (Math.min(a, b) + .05)).toBeGreaterThanOrEqual(4.5);
    });
});
