import { readFileSync } from 'node:fs';
import { URL } from 'node:url';
import { describe, expect, it } from 'vitest';

// Vitest does not process CSS, so the shell stylesheet is read as a file (hub redesign HX4).
const css = readFileSync(new URL('../src/components/shell.css', import.meta.url), 'utf8');
const conf = JSON.parse(readFileSync(new URL('../src-tauri/tauri.conf.json', import.meta.url), 'utf8'));
const media = [...css.matchAll(/@media \(max-width: (\d+)px\) \{([\s\S]*?)\n\}/g)].map(([, width, body]) => ({ width: Number(width), body }));

describe('shell layout', () => {
    it('shows the left rail beside the page by default', () => {
        expect(css).toMatch(/\.app \{[^}]*grid-template-columns: var\(--rail-width\) minmax\(0, 1fr\)/);
        expect(css).toMatch(/\.nav-rail \{[^}]*flex-direction: column/);
    });
    it('keeps the left rail at the window minimum width and stacks it to a top bar only below it', () => {
        const minWidth = conf.app.windows[0].minWidth;
        expect(minWidth).toBe(1024);
        const stacking = media.filter(({ body }) => /\.app \{[^}]*grid-template-columns: minmax\(0, 1fr\);[^}]*grid-template-rows: auto minmax\(0, 1fr\)/.test(body));
        expect(stacking).toHaveLength(1);
        expect(stacking[0].width).toBeLessThan(minWidth);
        expect(stacking[0].body).toMatch(/\.nav-rail \{[^}]*flex-direction: row/);
        expect(stacking[0].body).toMatch(/\.nav-list \{[^}]*flex-direction: row/);
    });
    it('never hides the rail: every page stays reachable at every width', () => {
        expect(css).not.toMatch(/\.nav-(rail|list|item)[^{]*\{[^}]*display: none/);
        // The narrowest layout hides only the labels visually; each button keeps its name.
        const narrow = media.find(({ width }) => width < 600);
        expect(narrow?.body).toMatch(/\.nav-label \{[^}]*clip-path: inset\(50%\)/);
    });
    it('gives rail controls 44 px targets', () => {
        for (const selector of ['.nav-item', '.rail-friends']) expect(css).toMatch(new RegExp(`\\${selector} \\{[^}]*min-height: var\\(--target-min\\)`));
        expect(readFileSync(new URL('../src/theme/tokens.css', import.meta.url), 'utf8')).toContain('--target-min: 44px');
    });
});
