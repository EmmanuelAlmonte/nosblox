import { readFileSync } from 'node:fs';
import { URL } from 'node:url';
import { describe, expect, it } from 'vitest';

// Vitest does not process CSS, so the stylesheet is read as a file.
const css = readFileSync(new URL('../src/styles.css', import.meta.url), 'utf8');
const conf = JSON.parse(readFileSync(new URL('../src-tauri/tauri.conf.json', import.meta.url), 'utf8'));
const blocks = [...css.matchAll(/@media\(max-width:(\d+)px\)\s*\{([\s\S]*?)\n\}/g)];

describe('sidebar at the window minimum width', () => {
    it('keeps friends and invites reachable down to the window minimum', () => {
        const minWidth = conf.app.windows[0].minWidth;
        expect(minWidth).toBe(1024);
        const hiding = blocks.filter(([, , body]) => /\.rail\s*\{[^}]*display:none/.test(body)).map(([, width]) => Number(width));
        expect(hiding.length).toBeGreaterThan(0);
        for (const width of hiding) expect(width).toBeLessThan(minWidth);
        const narrow = blocks.find(([, width]) => width === '1099');
        expect(narrow[2]).toMatch(/\.layout\s*\{\s*grid-template-columns:minmax\(0,1fr\) 240px/);
    });
});
