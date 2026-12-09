import { execFileSync } from 'node:child_process';
import { execPath } from 'node:process';
import { test } from 'vitest';

test('Vitest’s module lexer decodes specifiers with code generation disabled', () => {
  execFileSync(execPath, [
    '--disallow-code-generation-from-strings',
    '--experimental-import-meta-resolve',
    '--input-type=module',
    '--eval',
    String.raw`
      import assert from 'node:assert/strict';
      import { createRequire } from 'node:module';
      import { pathToFileURL } from 'node:url';

      const require = createRequire(import.meta.url);
      const vitest = pathToFileURL(require.resolve('vitest/package.json'));
      const { init, parse } = await import(import.meta.resolve('es-module-lexer', vitest.href));
      await (typeof init === 'function' ? init() : init);

      const [[specifier], , , hasModuleSyntax] = parse('import "./d\\x65p.js"; export {};');
      assert.equal(specifier.specifier ?? specifier.n, './dep.js');
      assert.equal(hasModuleSyntax, true);
      assert.equal(parse('module.exports = {};')[3], false);
    `,
  ]);
});
