import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { catalogFixtures, gameLookup } from '../src/api/fixtures';
import { primaryAction } from '../src/api/policy';
import type { LauncherPackage } from '../src/api/types';
import { EntryTile, entryState } from '../src/components/EntryTile';
import { Cover, Thumbnail } from '../src/components/Cover';

const render = (pkg: LauncherPackage) => renderToStaticMarkup(React.createElement(EntryTile, { pkg, open: () => {} }));
// Discover and My games show tiles (hub redesign HX5): cover, title, state line and check chips.
// The whole tile opens the item page; no tile starts a launch or an install.
describe('catalog tiles', () => {
    for (const pkg of catalogFixtures) {
        it(`${pkg.id}: readable title, state line, check chips and one open control`, () => {
            const html = render(pkg);
            expect(html).toContain(pkg.displayTitle);
            expect(html).toContain(pkg.author);
            expect(html).toContain(`aria-label="Open ${pkg.displayTitle}, ${entryState(pkg).label}"`);
            expect(html).toContain('class="checks-chips"');
            expect(html).not.toContain('btn-play');
            for (const game of pkg.games) expect(html).toContain(`aria-label="${gameLookup[game].name}"`);
            // One button, never nested.
            const buttons = html.match(/<button\b[\s\S]*?<\/button>/g) ?? [];
            expect(buttons.filter(button => button.includes('tile-open'))).toHaveLength(1);
            for (const button of buttons) expect(button.match(/<button\b/g)).toHaveLength(1);
        });
    }
    it.each(['play', 'setup', 'get-game', 'blocked', 'playing'] as const)('a %s package opens its page and starts nothing', kind => {
        const base = catalogFixtures.find(p => primaryAction(p).kind === kind);
        const pkg = base ?? { ...catalogFixtures[0]!, state: 'playing' as const };
        expect(primaryAction(pkg).kind).toBe(kind);
        const opened: string[] = [];
        const tree = EntryTile({ pkg, open: id => opened.push(id) });
        const open = (tree.props as { children: React.ReactElement<{ className?: string; onClick?: () => void }>[] }).children.find(child => child?.props?.className === 'tile-open')!;
        open.props.onClick!();
        expect(opened).toEqual([pkg.id]);
        expect(render(pkg)).toContain(entryState(pkg).label);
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
