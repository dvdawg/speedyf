/** Guard on custom properties: every `var(--x)` in a stylesheet under src
 * names a property some stylesheet defines, or one a component sets inline
 * (a `'--x'` key in a style object). A renamed token otherwise fails
 * silently: the declaration goes invalid and the border, fill or colour
 * simply disappears. */
import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { describe, expect, it } from 'vitest';

const SRC = join(process.cwd(), 'src');

function files(dir: string, test: (name: string) => boolean): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return files(path, test);
    return test(entry.name) ? [path] : [];
  });
}

const stripComments = (css: string) => css.replace(/\/\*[\s\S]*?\*\//g, '');

describe('custom properties', () => {
  it('uses only properties a stylesheet defines or a component sets inline', () => {
    const sheets = files(SRC, (n) => n.endsWith('.css')).map((path) => ({
      file: relative(SRC, path),
      css: stripComments(readFileSync(path, 'utf8')),
    }));
    const defined = new Set(
      sheets.flatMap(({ css }) => [...css.matchAll(/(--[\w-]+)\s*:/g)].map((m) => m[1]!))
    );
    // Set from script: style={{ '--x': … }} or style.setProperty('--x', …).
    for (const path of files(SRC, (n) => /\.tsx?$/.test(n) && !/\.test\.tsx?$/.test(n))) {
      const source = readFileSync(path, 'utf8');
      for (const m of source.matchAll(/['"`](--[\w-]+)['"`]/g)) defined.add(m[1]!);
    }
    const missing = sheets.flatMap(({ file, css }) =>
      [...css.matchAll(/var\(\s*(--[\w-]+)/g)]
        .map((m) => m[1]!)
        .filter((name) => !defined.has(name))
        .map((name) => `${file}: ${name}`)
    );
    expect([...new Set(missing)]).toEqual([]);
  });
});
