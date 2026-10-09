import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { catalogFixtures, gameLookup } from '../src/api/fixtures';
import { MockApi } from '../src/api/mock';
import { primaryAction } from '../src/api/policy';
import type { LauncherPackage, ProgressStep } from '../src/api/types';
import { PackageCard, cardActionLabel, launchFromCard } from '../src/components/PackageCard';
import { PackagePrimaryAction } from '../src/screens/PackageScreen';
import { Cover, Thumbnail } from '../src/components/Cover';

const render = (pkg: LauncherPackage) => renderToStaticMarkup(React.createElement(PackageCard, { pkg, api: new MockApi(0), open: () => {} }));
describe('catalog cards', () => {
    for (const pkg of catalogFixtures) {
        it(`${pkg.id}: readable metadata, named badges and separate controls`, () => {
            const html = render(pkg);
            expect(html).toContain(pkg.displayTitle);
            expect(html).toContain(`class="card-sub">${pkg.author}`);
            expect(html).not.toContain('Only on this PC');
            expect(html.includes('>Local</span>')).toBe(pkg.isLocal);
            if (pkg.maturity) expect(html).toContain(pkg.maturity);
            for (const game of pkg.games) {
                expect(html).toContain(`aria-label="${gameLookup[game].name}"`);
                expect(html).toContain('aria-describedby=');
                expect(html).toContain(`role="tooltip" class="game-tooltip">${gameLookup[game].name}`);
            }
            // Match each complete button: none may contain another opening button.
            for (const button of html.match(/<button\b[\s\S]*?<\/button>/g) ?? [])
                expect(button.match(/<button\b/g)).toHaveLength(1);
            expect(html).toContain('Details for');
            expect(html).toContain('role="status" aria-live="polite"');
        });
    }
    it.each(['play', 'setup', 'get-game', 'blocked', 'playing'] as const)('renders %s policy', kind => {
        const base = catalogFixtures.find(p => primaryAction(p).kind === kind);
        const pkg = base ?? { ...catalogFixtures[0]!, state: 'playing' as const };
        const action = primaryAction(pkg);
        expect(action.kind).toBe(kind);
        const html = render(pkg);
        expect(html).toContain(cardActionLabel(action));
        if (kind === 'blocked' || kind === 'playing') expect(html).not.toContain('class="btn btn-play"');
        if (kind === 'get-game') expect(html).toContain('Get Fallout 4 →');
    });
    it('consumes grid launch progress through playing with MockApi(0)', async () => {
        const api = new MockApi(0);
        const steps: ProgressStep[] = [];
        await launchFromCard(api, 'hl2rs', step => steps.push(step));
        expect(steps.map(step => step.state)).toEqual(['starting', 'playing']);
        expect((await api.getPackage('hl2rs')).state).toBe('playing');
    });
    it('propagates launch errors for the card alert', async () => {
        await expect(launchFromCard(new MockApi(0), 'owcraft', () => {})).rejects.toThrow();
    });
    it.each(catalogFixtures.filter(p => p.kind === 'port'))('$id has original typographic cover art', pkg => {
        const html = renderToStaticMarkup(React.createElement(Cover, { games: pkg.games, port: true }));
        expect(html).toContain(`port-art-${pkg.games[0]}`);
        expect(html).toContain(gameLookup[pkg.games[0]!].name.toUpperCase());
        expect(html).not.toContain('Two worlds. One game.');
    });
});

describe('new cover and card text contrast', () => {
    function luminance(hex: string) {
        const rgb = [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16) / 255).map(c => c <= .04045 ? c / 12.92 : ((c + .055) / 1.055) ** 2.4);
        return rgb[0]! * .2126 + rgb[1]! * .7152 + rgb[2]! * .0722;
    }
    it.each([
        ['#fff5e9', '#71300d'], ['#fff5e9', '#69271d'], ['#fff5e9', '#44306b'], ['#fff5e9', '#245347'],
        ['#eeeaf7', '#15141d'], ['#ffb4b4', '#16141d'], ['#5fd39a', '#16141d'], ['#f2a65a', '#16141d'],
    ])('%s on %s meets AA', (text, background) => {
        const a = luminance(text), b = luminance(background);
        expect((Math.max(a, b) + .05) / (Math.min(a, b) + .05)).toBeGreaterThanOrEqual(4.5);
    });
});

describe('blocked Details action', () => {
    it.each([
        ['skycraft', true, 'Launch blocked'],
        ['owcraft', false, 'Blocked'],
    ] as const)('%s uses a short, disabled label and a linked reason', (id, driftBlocked, label) => {
        const pkg = catalogFixtures.find(p => p.id === id)!;
        const action = primaryAction(driftBlocked ? { ...pkg, state: 'drift-blocked' } : pkg);
        expect(action.kind).toBe('blocked');
        const html = renderToStaticMarkup(React.createElement(PackagePrimaryAction, { action, driftBlocked, reasonId: 'blocked-reason', busy: false, planning: false, onClick: () => {} }));
        expect(html).toContain(`>${label}</button>`);
        expect(html).toContain('disabled=""');
        expect(html).toContain('aria-describedby="blocked-reason"');
        expect(html).toContain('package-blocked-action');
        expect(html).not.toContain('btn-play');
        if (action.kind === 'blocked') expect(html).not.toContain(action.reason);
    });
});

describe('library thumbnails', () => {
    const thumb = (games: string[], fallback = 'XX') => renderToStaticMarkup(React.createElement(Thumbnail, { games, fallback }));
    it('splits a mashup across both bundled covers', () => {
        const html = thumb(['skyrim', 'minecraft']);
        expect(html).toContain('class="thumb thumb-mashup"');
        expect(html).toContain('src="/art/skyrim.webp"');
        expect(html).toContain('src="/art/minecraft.webp"');
        expect(html).toContain('aria-hidden="true"');
    });
    it('uses one cover for a single game', () => {
        const html = thumb(['hl2']);
        expect(html).toContain('class="thumb"');
        expect(html.match(/<img/g)).toHaveLength(1);
    });
    it.each([[['rainbow-six-siege']], [['constructor']], [[]]])('keeps the text badge without bundled art: %j', games => {
        const html = thumb(games, 'RA');
        expect(html).toBe('<span class="gicon" aria-hidden="true">RA</span>');
    });
});
