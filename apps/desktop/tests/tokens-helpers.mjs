import { readFileSync } from 'node:fs';
import { URL } from 'node:url';
// Reads src/theme/tokens.css (Vitest does not process CSS) and resolves each theme's values.

export const tokensCss = readFileSync(new URL('../src/theme/tokens.css', import.meta.url), 'utf8');

function declarations(body) {
  return Object.fromEntries([...body.matchAll(/(--[a-z0-9-]+)\s*:\s*([^;]+);/g)].map(([, name, value]) => [name, value.trim()]));
}
/** The block that follows `selector` (first match), without nested blocks. */
export function block(selector, css = tokensCss) {
  const start = css.indexOf(selector);
  if (start < 0) throw new Error(`no block ${selector}`);
  const open = css.indexOf('{', start);
  return css.slice(open + 1, css.indexOf('}', open));
}
export const darkBlock = () => block(':root {');
export const mediaLightBlock = () => block(':root:not([data-theme="dark"])');
export const forcedLightBlock = () => block(':root[data-theme="light"]');

/** Every custom property of a theme, with var() references resolved. */
export function cssTheme(name) {
  const values = { ...declarations(darkBlock()), ...(name === 'light' ? declarations(forcedLightBlock()) : {}) };
  const resolve = value => value.replace(/var\((--[a-z0-9-]+)\)/g, (_, ref) => resolve(values[ref] ?? ''));
  return Object.fromEntries(Object.entries(values).map(([key, value]) => [key, resolve(value)]));
}
function rgb(color) {
  const hex = color.match(/^#([0-9a-f]{6})$/i);
  if (hex) return [0, 2, 4].map(i => parseInt(hex[1].slice(i, i + 2), 16));
  throw new Error(`not an opaque hex colour: ${color}`);
}
export function luminance(color) {
  return rgb(color).map(c => c / 255).map(c => c <= .04045 ? c / 12.92 : ((c + .055) / 1.055) ** 2.4)
    .reduce((sum, c, i) => sum + c * [.2126, .7152, .0722][i], 0);
}
export function ratio(text, background) {
  const a = luminance(text), b = luminance(background);
  return (Math.max(a, b) + .05) / (Math.min(a, b) + .05);
}
