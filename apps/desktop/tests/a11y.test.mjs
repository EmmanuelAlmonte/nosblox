import { readFileSync } from 'node:fs';
import { URL } from 'node:url';
import { describe, expect, it } from 'vitest';

// Rendered Edge samples cover small text, including composited disabled labels.
// Resolve theme tokens from source so changing a token reruns its actual pairs.
const css = readFileSync(new URL('../src/styles.css', import.meta.url), 'utf8');
const originalTokens = { bg:'#0d0c12', panel:'#16141d', raised:'#1f1c29', fg:'#ecebf3', muted:'#aaa5bb', faint:'#9b97ad', accent:'#a37bff', 'accent-ink':'#120a24', 'accent-tint':'#2a2142', copper:'#e0814a', 'copper-tint':'#33231a', zap:'#ffd23f', 'zap-ink':'#2a2100', ok:'#5fd39a', 'ok-tint':'#15291f', warn:'#f2a65a', 'warn-tint':'#2e2216', bad:'#ff6b6b', 'bad-tint':'#321818' };
function resolve(hex) {
  const token = Object.entries(originalTokens).find(([, value]) => value === hex)?.[0];
  if (hex === '#211305') return css.match(/\.icon-gtasa\s*\{[^}]*color:(#[0-9a-f]{6})/)[1];
  return token ? css.match(new RegExp('--' + token + ':(#[0-9a-f]{6})'))[1] : hex;
}
function luminance(hex) {
  const rgb = [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16) / 255).map(c => c <= .04045 ? c / 12.92 : ((c + .055) / 1.055) ** 2.4);
  return rgb[0] * .2126 + rgb[1] * .7152 + rgb[2] * .0722;
}
function ratio(text, background) {
  const a = luminance(resolve(text)), b = luminance(resolve(background));
  return (Math.max(a, b) + .05) / (Math.min(a, b) + .05);
}

describe('rendered small text contrast', () => {
  it.each([
    ['.btn-play, .accept, .skip-link', '#120a24', '#a37bff'],
    ['.btn, .small-btn, .amounts, .seg, .friend-tooltip', '#ecebf3', '#1f1c29'],
    ['.nav button, input/textarea::placeholder', '#aaa5bb', '#0d0c12'],
    ['.profile-avatar, .seg[aria-pressed]', '#ecebf3', '#2a2142'],
    ['Small headings, .card-title, .lib-name, labels, select text, .header-tooltip', '#ecebf3', '#16141d'],
    ['.card-sub, .meta, .status-line, .lib-sub, .friend .what, .friend-joinability, .filters, search::placeholder, legend', '#aaa5bb', '#16141d'],
    ['.mock-badge, .b-warn, .ico-warn', '#f2a65a', '#2e2216'],
    ['.icon-skyrim', '#dbe5e6', '#3b4d56'],
    ['.icon-minecraft', '#10240a', '#6aab3d'],
    ['.b-mashup', '#bb9eff', '#2a2142'],
    ['.b-plain, .sidebar-game-badge, .seg span, .package-blocked-action, neutral disabled buttons', '#aaa5bb', '#1f1c29'],
    ['.ok-text', '#5fd39a', '#16141d'],
    ['Small body text, code, inputs, toast-independent labels', '#ecebf3', '#0d0c12'],
    ['.filters[aria-pressed]', '#0d0c12', '#ecebf3'],
    ['.icon-gtasa', '#211305', '#a87537'],
    ['.icon-skate3', '#f2efe6', '#45607f'],
    ['.warn-text, missing-game action', '#f2a65a', '#16141d'],
    ['.port-art-dide span', '#fff5e9', '#245347'],
    ['.icon-dide', '#f1e7cf', '#45604f'],
    ['.b-port', '#e0814a', '#33231a'],
    ['.icon-outerwilds', '#f4d58d', '#24356b'],
    ['.icon-fallout4', '#1f1c0b', '#9d8f51'],
    ['.port-art-ror2 span', '#fff5e9', '#44306b'],
    ['.icon-ror2', '#f6dfa9', '#5a3f7d'],
    ['.port-art-hl2 span', '#fff5e9', '#71300d'],
    ['.icon-hl2', '#2a1405', '#e2782a'],
    ['.port-art-bo2 span', '#fff5e9', '#69271d'],
    ['.icon-bo2', '#f0d3c9', '#3d464c'],
    ['.invite-card .friend-joinability, .notice, .seg[aria-pressed] span', '#aaa5bb', '#2a2142'],
    ['.hint, .eyebrow outside panels', '#9b97ad', '#0d0c12'],
    ['.hint, .eyebrow inside panels', '#9b97ad', '#16141d'],
    ['.b-ok, .ico-ok, .toast', '#5fd39a', '#15291f'],
    ['.btn-zap, .amounts[aria-pressed]', '#ffd23f', '#1f1c29'],
    ['.btn-play.is-playing:disabled', '#06210f', '#5fd39a'],
    ['.error notice', '#ff6b6b', '#321818'],
    ['.btn-zap-solid', '#2a2100', '#ffd23f'],
    ['.game-tooltip, .card-playing', '#eeeaf7', '#15141d'],
    ['.card-live (transient grid launch)', '#eeeaf7', '#16141d'],
    ['.card-error (transient grid launch)', '#ffb4b4', '#16141d'],
    ['.error-text, .state-box.error p', '#ff6b6b', '#16141d'],
    ['.hint inside raised confirmations', '#9b97ad', '#1f1c29'],
    ['.card-details-label', '#ecebf3', '#15141d'],
    ['setup: .file-label', '#ecebf3', '#0d0c12'],
    ['setup: .file-label-section', '#aaa5bb', '#0d0c12'],
    ['setup: .drop-zone, .guide-avoid, .disclosure summary', '#aaa5bb', '#16141d'],
    ['setup: .drop-zone.is-over text', '#ecebf3', '#2a2142'],
    ['setup: .ico.ico-bad', '#ff6b6b', '#321818'],
    ['setup: .get-btn (accent)', '#120a24', '#a37bff'],
  ])('%s: %s on %s meets AA', (_selector, text, background) => {
    expect(ratio(text, background)).toBeGreaterThanOrEqual(4.5);
  });
  it('setup styles use theme tokens only, so the pairs above are the real ones', () => {
    const setup = readFileSync(new URL('../src/components/setup.css', import.meta.url), 'utf8');
    expect(setup).not.toMatch(/#[0-9a-f]{3,8}\b|rgb|hsl/i);
  });
  // Tip dialog and capability reports (zap.css, reports.css): each text colour on the surfaces it sits on.
  it.each([
    ['zap: .zap-provider in the dialog; reports: .report-state, .report-diff in a panel', '#f2a65a', '#16141d'],
    ['zap: .zap-provider in the review box; reports: .report-state, .report-diff in the plan box', '#f2a65a', '#1f1c29'],
    ['zap: .social-tip on a friend row', '#ffd23f', '#1f1c29'],
    ['zap: .zap-key, .zap-receipt, .zap-history li in a panel or dialog', '#aaa5bb', '#16141d'],
    ['zap: .zap-key in the review box; reports: .report text, .evidence-rows dd in the plan box', '#aaa5bb', '#1f1c29'],
    ['reports: .report-evidence summary in a panel', '#9b97ad', '#16141d'],
    ['reports: .report-evidence summary in the plan box', '#9b97ad', '#1f1c29'],
    ['reports: .report-lead, .report-caps b, .evidence-rows dt', '#ecebf3', '#1f1c29'],
  ])('%s: %s on %s meets AA', (_selector, text, background) => {
    expect(ratio(text, background)).toBeGreaterThanOrEqual(4.5);
  });
  it.each(['zap.css', 'reports.css'])('%s uses theme tokens only, and no ok colour for a report or a check', name => {
    const sheet = readFileSync(new URL(`../src/components/${name}`, import.meta.url), 'utf8');
    expect(sheet).not.toMatch(/#[0-9a-f]{3,8}\b|rgb|hsl/i);
    expect(sheet).not.toMatch(/var\(--ok/);
  });
});

describe('focus indicator contrast', () => {
  it.each(['#a37bff', '#e0814a'])('%s contrasts against the dark focus halo', color => {
    expect(ratio(color, '#0d0c12')).toBeGreaterThanOrEqual(3);
  });
});

// Disabled labels must remain readable when opacity composites the whole button.
describe('disabled label opacity', () => {
  const opacity = Number(css.match(/button:disabled\s*\{[^}]*opacity:([\d.]+)/)[1]);
  function composite(top, below) {
    return '#' + [1, 3, 5].map(i => Math.round(parseInt(resolve(top).slice(i, i + 2), 16) * opacity + parseInt(resolve(below).slice(i, i + 2), 16) * (1 - opacity)).toString(16).padStart(2, '0')).join('');
  }
  it.each([
    ['neutral invite/plan approval', '#aaa5bb', '#1f1c29', '#16141d'],
    ['playing', '#06210f', '#5fd39a', '#0d0c12'],
  ])('%s retains AA after group opacity', (_name, text, background, parent) => {
    expect(ratio(composite(text, parent), composite(background, parent))).toBeGreaterThanOrEqual(4.5);
  });
});
