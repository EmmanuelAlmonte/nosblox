import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { URL, fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { cssTheme, darkBlock, forcedLightBlock, mediaLightBlock, tokensCss } from './tokens-helpers.mjs';

// Hub redesign HX3: tokens.css is the only place colours live.
const src = fileURLToPath(new URL('../src/', import.meta.url));
function cssFiles(dir) {
  return readdirSync(dir).flatMap(name => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? cssFiles(path) : name.endsWith('.css') ? [path] : [];
  });
}
const tokenFile = join(src, 'theme', 'tokens.css');
// Hex, rgb()/rgba(), hsl()/hsla(), hwb(), lab/lch/oklab/oklch() and named colours other than the allowed keywords.
const literal = /#[0-9a-f]{3,8}\b|\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)\(/i;
const named = /(?<![\w-])(?:white|black|red|green|blue|gray|grey|silver|yellow|orange|purple|pink|brown|navy|teal|maroon|olive|lime|aqua|fuchsia)(?![\w-])/i;

describe('colour literals', () => {
  const files = cssFiles(src).filter(path => path !== tokenFile);
  it('finds the stylesheets to check', () => {
    expect(files.length).toBeGreaterThan(10);
    expect(files.some(path => path.endsWith('styles.css'))).toBe(true);
  });
  it.each(files.map(path => [path.slice(src.length).replaceAll('\\', '/'), path]))('%s has no colour literal (only tokens, transparent, currentColor, inherit)', (_name, path) => {
    const css = readFileSync(path, 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
    const lines = css.split('\n').filter(line => literal.test(line) || named.test(line.replace(/white-space\s*:[^;]+/g, '')));
    expect(lines).toEqual([]);
  });
  it('the check itself catches each kind of literal', () => {
    for (const sample of ['color:#fff', 'color:#a37bff', 'background:rgba(0,0,0,.5)', 'color:hsl(0 0% 0%)', 'color:oklch(50% .1 200)'])
      expect(literal.test(sample), sample).toBe(true);
    expect(named.test('color:white')).toBe(true);
    for (const sample of ['color:transparent', 'color:currentColor', 'color:inherit', 'color:var(--color-text)', 'white-space:nowrap'.replace(/white-space\s*:[^;]+/g, '')])
      expect(literal.test(sample) || named.test(sample), sample).toBe(false);
  });
});

describe('tokens.css', () => {
  const required = ['--color-bg', '--color-rail', '--color-surface-1', '--color-surface-2', '--color-line', '--color-text', '--color-text-muted', '--color-text-subtle',
    '--color-accent', '--color-accent-ink', '--color-accent-soft', '--color-positive', '--color-positive-soft', '--color-notice', '--color-notice-soft',
    '--color-danger', '--color-danger-soft', '--color-focus', '--font-display', '--font-body', '--font-mono',
    '--radius-sm', '--radius-md', '--radius-lg', '--radius-xl', ...[1, 2, 3, 4, 5, 6, 7, 8].map(n => `--space-${n}`), '--shadow-1'];
  it.each(required)('defines %s', name => {
    expect(darkBlock()).toMatch(new RegExp(`${name}\\s*:`));
  });
  it('uses the spec 6.3 dark values', () => {
    const dark = cssTheme('dark');
    expect({ bg: dark['--color-bg'], rail: dark['--color-rail'], s1: dark['--color-surface-1'], s2: dark['--color-surface-2'], line: dark['--color-line'],
      text: dark['--color-text'], muted: dark['--color-text-muted'], subtle: dark['--color-text-subtle'], accent: dark['--color-accent'],
      positive: dark['--color-positive'], notice: dark['--color-notice'] }).toEqual({ bg: '#0D0F13', rail: '#12151B', s1: '#151920', s2: '#1A1F2B', line: '#252B38',
      text: '#E9ECF2', muted: '#B4BCCB', subtle: '#8E98AA', accent: '#8B9BFF', positive: '#9FE3C4', notice: '#F2C879' });
  });
  it('is dark by default, follows the system light setting unless forced dark, and can be forced light', () => {
    expect(darkBlock()).toContain('color-scheme: dark');
    expect(tokensCss).toMatch(/@media \(prefers-color-scheme: light\)\s*\{\s*:root:not\(\[data-theme="dark"\]\)/);
    expect(forcedLightBlock()).toContain('color-scheme: light');
  });
  it('keeps the system-light and forced-light blocks identical', () => {
    const norm = body => body.split('\n').map(line => line.trim()).filter(Boolean).join('\n');
    expect(norm(mediaLightBlock())).toBe(norm(forcedLightBlock()));
  });
  it('gives the light theme every role the dark theme overrides, except the fixed art values', () => {
    const light = Object.keys(cssTheme('light')).filter(name => forcedLightBlock().includes(`${name}:`));
    for (const name of required.filter(name => name.startsWith('--color-'))) expect(light, name).toContain(name);
    expect(light.some(name => name.startsWith('--art-'))).toBe(false);
  });
  it('uses system font stacks only: no font files, @font-face or remote fonts anywhere', () => {
    for (const path of cssFiles(src)) {
      const css = readFileSync(path, 'utf8');
      expect(css, path).not.toMatch(/@font-face|@import|fonts\.googleapis|\bUnbounded\b|\bOnest\b|JetBrains/);
    }
    expect(tokensCss).toMatch(/--font-display:[^;]*"Segoe UI Variable Display"[^;]*system-ui/);
    expect(tokensCss).toMatch(/--font-body:[^;]*system-ui/);
  });
});
