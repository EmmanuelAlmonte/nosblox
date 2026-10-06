import { readFileSync, writeFileSync, existsSync, readdirSync } from 'node:fs';
import { resolve, dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createHash } from 'node:crypto';
const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const lock = JSON.parse(readFileSync(join(root, 'package-lock.json'), 'utf8'));
const metadata = JSON.parse(readFileSync(join(root, '.cargo-metadata.json'), 'utf8'));
const texts = new Map();
const npm = []; const rust = [];
function addText(path, owner) {
  const text = readFileSync(path, 'utf8').replace(/\r\n/g, '\n').replace(/[ \t]+$/gm, '').trim();
  const hash = createHash('sha256').update(text).digest('hex');
  const record = texts.get(hash) ?? { text, owners: [] }; record.owners.push(owner); texts.set(hash, record);
}
function scan(directory, owner) {
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    if (entry.isFile() && /^(licen[sc]e|copying|notice)([._-]|$)/i.test(entry.name) && !/\.(rs|json)$/.test(entry.name)) addText(join(directory, entry.name), owner);
  }
}
for (const path of Object.keys(lock.packages).filter(Boolean)) {
  const directory = join(root, path); const manifest = join(directory, 'package.json'); if (!existsSync(manifest)) continue;
  const pkg = JSON.parse(readFileSync(manifest, 'utf8')); const owner = `${pkg.name}@${pkg.version}`;
  npm.push(`| ${pkg.name} | ${pkg.version} | ${typeof pkg.license === 'string' ? pkg.license : JSON.stringify(pkg.license ?? 'not declared')} |`); scan(directory, owner);
}
for (const pkg of metadata.packages.filter(p => p.source?.startsWith('registry+'))) {
  const owner = `${pkg.name}@${pkg.version}`; rust.push(`| ${pkg.name} | ${pkg.version} | ${pkg.license ?? 'not declared'} |`); scan(dirname(pkg.manifest_path), owner);
}
const output = [
  '# Desktop dependency licence inventory', '',
  'Generated from the installed npm manifests and offline Cargo metadata on 2026-10-05.',
  'Includes build/dev dependencies; not every dependency is part of the shipped UI.',
  'The all-platform lockfiles can include uninstalled target-specific packages.',
  'Full licence/NOTICE texts found in dependency roots follow; identical texts are grouped.',
  'Licences not found in package roots are not claimed to be copied here. Registry sources retain their licences.', '',
  `## npm: ${npm.length} installed packages`, '', '| Package | Version | Declared licence |', '|---|---|---|', ...npm.sort(), '',
  `## Cargo: ${rust.length} resolved Windows graph packages`, '', '| Package | Version | Declared licence |', '|---|---|---|', ...rust.sort(), '',
  '## Discovered licence and NOTICE texts', '',
];
let index = 0;
for (const record of texts.values()) { output.push(`### Text ${++index}`, '', record.owners.join(', '), '', '```text', record.text, '```', ''); }
writeFileSync(join(root, 'docs/third-party-licences.md'), output.join('\n'));
process.stdout.write(JSON.stringify({ npmPackages: npm.length, cargoWindowsPackages: rust.length, uniqueLicenceTexts: texts.size }) + '\n');
