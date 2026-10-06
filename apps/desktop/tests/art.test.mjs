import { readFileSync, readdirSync, statSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { URL } from 'node:url';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { gameLookup, catalogFixtures } from '../src/api/fixtures';
import { Cover } from '../src/components/Cover';

const provenance = readFileSync(new URL('../docs/art-provenance.md', import.meta.url), 'utf8');
const css = readFileSync(new URL('../src/components/cards.css', import.meta.url), 'utf8');
const render = props => renderToStaticMarkup(createElement(Cover, props));

describe('bundled original cover art', () => {
    it.each(Object.keys(gameLookup))('%s has a bounded WebP and exact provenance', game => {
        const file = `public/art/${game}.webp`;
        const url = new URL(`../${file}`, import.meta.url);
        const bytes = readFileSync(url);
        expect(statSync(url).size).toBeLessThan(400000);
        expect(bytes.subarray(0, 4).toString()).toBe('RIFF');
        expect(bytes.subarray(8, 12).toString()).toBe('WEBP');
        const entry = provenance.split(`## ${game}\n`)[1]?.split('\n## ')[0];
        expect(entry).toContain(`File: \`${file}\``);
        expect(entry).toContain(`Bytes: ${bytes.length}`);
        expect(entry).toContain(`SHA-256: \`${createHash('sha256').update(bytes).digest('hex')}\``);
        expect(entry).toContain('Exact prompt:');
        expect(entry).toContain('individually reviewed by Codex');
    });
    it('ships exactly the ten game illustrations', () => {
        expect(readdirSync(new URL('../public/art/', import.meta.url)).sort()).toEqual(Object.keys(gameLookup).map(g => `${g}.webp`).sort());
    });
    it.each(Object.keys(gameLookup))('%s renders same-origin decorative lazy art and our title', game => {
        const html = render({ games: [game], port: true });
        expect(html).toContain(`src="/art/${game}.webp"`);
        expect(html).toContain('alt="" loading="lazy"');
        expect(html).toContain(gameLookup[game].name.toUpperCase());
        expect(html).toContain('RUST PORT');
        expect(html).toContain(`aria-label="${gameLookup[game].name}"`);
        expect(html).toContain('role="tooltip"');
        expect(html).not.toContain('<canvas');
        expect(html).not.toContain('https://');
    });
    it.each(catalogFixtures.filter(pkg => pkg.games.length > 1))('$id retains two named images and the diagonal seam', pkg => {
        const html = render({ games: pkg.games });
        for (const game of pkg.games) {
            expect(html).toContain(`src="/art/${game}.webp"`);
            expect(html).toContain(gameLookup[game].name);
        }
        expect(html).toContain('cover-mashup');
        expect(html).toContain('cover-art-left');
        expect(html).toContain('cover-art-right');
        expect(html).toContain('class="cover-seam" aria-hidden="true"');
        expect(css).toContain('clip-path:polygon(59.375% 0,100% 0,100% 100%,41.666667% 100%)');
        expect(css).toMatch(/\.cover-seam\s*\{[^}]*background:#a37bff;[^}]*clip-path:polygon/);
    });
    it('loads hero art eagerly when requested', () => {
        expect(render({ games: ['skyrim', 'minecraft'], lazy: false }).match(/loading="eager"/g)).toHaveLength(2);
    });
    it('uses our bundled display font and bounded title backplates', () => {
        for (const selector of ['cover-names span', 'port-wordmark strong']) {
            const rule = css.match(new RegExp('\\.' + selector + ' \\{([^}]+)\\}'))[1];
            expect(rule).toContain('var(--font-display)');
            expect(rule).toContain(selector === 'cover-names span' ? 'background:#15141d' : 'background:rgba(13,12,18,.72)');
        }
    });
    it('bounds wordmark contrast even over a white image pixel', () => {
        const channels = css.match(/\.port-wordmark strong\s*\{[^}]*background:rgba\(([^)]+)\)/)[1].split(',').map(Number);
        const background = channels.slice(0, 3).map(c => c * channels[3] + 255 * (1 - channels[3]));
        const luminance = rgb => rgb.map(c => c / 255).map(c => c <= .04045 ? c / 12.92 : ((c + .055) / 1.055) ** 2.4).reduce((sum, c, i) => sum + c * [.2126, .7152, .0722][i], 0);
        expect((luminance([255, 245, 233]) + .05) / (luminance(background) + .05)).toBeGreaterThanOrEqual(4.5);
    });
});
