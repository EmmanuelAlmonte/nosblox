// Formatting uses the already-approved TypeScript compiler, no extra package.
import ts from 'typescript';
import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join, resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const printer = ts.createPrinter({ newLine: ts.NewLineKind.LineFeed });
function format(directory) {
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) format(path);
    else if (/\.(ts|tsx)$/.test(entry.name) && !entry.name.endsWith('.d.ts')) {
      const source = ts.createSourceFile(path, readFileSync(path, 'utf8'), ts.ScriptTarget.Latest, true, entry.name.endsWith('.tsx') ? ts.ScriptKind.TSX : ts.ScriptKind.TS);
      writeFileSync(path, printer.printFile(source));
    }
  }
}
format(join(root, 'src')); format(join(root, 'tests'));
// The authored CSS contains no comments or braces/semicolons inside strings.
const path = join(root, 'src/styles.css'); let depth = 0; let output = '';
for (const character of readFileSync(path, 'utf8')) {
  if (character === '{') { depth++; output += ' {\n' + '  '.repeat(depth); }
  else if (character === '}') { depth--; output = output.trimEnd() + '\n' + '  '.repeat(depth) + '}\n' + '  '.repeat(depth); }
  else if (character === ';') output += ';\n' + '  '.repeat(depth);
  else if (character !== '\n') output += character;
}
writeFileSync(path, output.trim() + '\n');
