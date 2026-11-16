import { readFileSync } from 'node:fs';
import { URL } from 'node:url';
import { describe, expect, it } from 'vitest';
import { cssTheme, ratio } from './tokens-helpers.mjs';

// Every text colour role on every surface it sits on, in both themes, read from tokens.css so a
// token change reruns its real pairs (hub redesign HX3: 4.5:1 for text).
const themes = { dark: cssTheme('dark'), light: cssTheme('light') };
const surfaces = ['--color-bg', '--color-rail', '--color-surface-1', '--color-surface-2'];
const textRoles = ['--color-text', '--color-text-muted', '--color-text-subtle', '--color-accent', '--color-positive', '--color-notice', '--color-danger', '--color-port', '--color-tip'];

describe.each(Object.keys(themes))('%s theme text contrast', name => {
  const theme = themes[name];
  it.each(textRoles.flatMap(text => surfaces.map(surface => [text, surface])))('%s on %s meets AA', (text, surface) => {
    expect(ratio(theme[text], theme[surface])).toBeGreaterThanOrEqual(4.5);
  });
  it.each([
    ['.btn-play, .nav-count, .skip-link', '--color-accent-ink', '--color-accent'],
    ['.btn-play.is-playing', '--color-positive-ink', '--color-positive'],
    ['.btn-zap-solid', '--color-tip-ink', '--color-tip'],
    ['.b-mashup, .toast-info', '--color-accent', '--color-accent-soft'],
    ['.invite-card, .notice, .seg[aria-pressed]', '--color-text', '--color-accent-soft'],
    ['.invite-card .friend-joinability, .notice text', '--color-text-muted', '--color-accent-soft'],
    ['.b-ok, .toast', '--color-positive', '--color-positive-soft'],
    ['.b-warn, .mock-badge', '--color-notice', '--color-notice-soft'],
    ['.b-bad, .error notice', '--color-danger', '--color-danger-soft'],
    ['.b-port', '--color-port', '--color-port-soft'],
    ['.toast message', '--color-text', '--color-positive-soft'],
    ['.toast-error message', '--color-text', '--color-danger-soft'],
    ['.filters[aria-pressed]', '--color-bg', '--color-text'],
    ['friend avatars', '--color-text', '--avatar-0'],
    ['friend avatars', '--color-text', '--avatar-1'],
    ['friend avatars', '--color-text', '--avatar-2'],
    ['friend avatars', '--color-text', '--avatar-3'],
    ['friend avatars', '--color-text', '--avatar-4'],
    ['friend avatars', '--color-text', '--avatar-5'],
  ])('%s: %s on %s meets AA', (_selector, text, background) => {
    expect(ratio(theme[text], theme[background])).toBeGreaterThanOrEqual(4.5);
  });
  it.each(['--color-focus', '--color-accent'])('%s focus ring reaches 3:1 on the ground and surfaces', token => {
    for (const surface of surfaces) expect(ratio(theme[token], theme[surface])).toBeGreaterThanOrEqual(3);
  });
  it.each(['--presence-online', '--presence-playing', '--presence-away', '--presence-offline'])('%s dot reaches 3:1 on the rail and panels', token => {
    for (const surface of ['--color-rail', '--color-surface-1']) expect(ratio(theme[token], theme[surface])).toBeGreaterThanOrEqual(3);
  });
});

// Art plates and game badges sit on cover art, which is the same in both themes.
describe('text over cover art', () => {
  const theme = themes.dark;
  it.each([
    ['.cover-names span, .card-details-label, .game-tooltip, .card-playing', '--art-on', '--art-plate-solid'],
    ...['skyrim', 'minecraft', 'bo2', 'hl2', 'ror2', 'outerwilds', 'fallout4', 'dide', 'gtasa', 'skate3'].map(game => [`.icon-${game}`, `--art-${game}-fg`, `--art-${game}-bg`]),
    ...['hl2', 'bo2', 'ror2', 'dide'].map(game => [`.port-art-${game} span`, '--art-on', `--art-port-${game}`]),
  ])('%s: %s on %s meets AA', (_selector, text, background) => {
    expect(ratio(theme[text], theme[background])).toBeGreaterThanOrEqual(4.5);
  });
});

describe('stylesheet rules that keep these pairs true', () => {
  const sheet = name => readFileSync(new URL(`../src/${name}`, import.meta.url), 'utf8');
  it.each(['components/zap.css', 'components/reports.css'])('%s uses no positive colour for a report or a check (VA rules)', name => {
    expect(sheet(name)).not.toMatch(/var\(--color-positive/);
  });
  it('keeps disabled labels at full opacity, so their pairs above are the composited ones', () => {
    expect(sheet('styles.css')).toMatch(/button:disabled\s*\{[^}]*opacity:1\b/);
  });
  it('respects reduced motion', () => {
    expect(sheet('styles.css')).toMatch(/@media\s*\(prefers-reduced-motion:\s*reduce\)/);
  });
  it('shows a visible focus ring from the focus token', () => {
    expect(sheet('styles.css')).toMatch(/:focus-visible\s*\{[^}]*outline:3px solid var\(--color-focus\)/);
  });
});
