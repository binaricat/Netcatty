import { test } from 'node:test';
import assert from 'node:assert/strict';
import { colorRanges } from './editor-input-colors.mjs';

// The Electron editor inherits Monaco's vs/vs-dark token colors and enables
// bracket pair colorization. All three SQL grammars use the .sql postfix.
const palettes = [
  { dark: false, predefined: 0xc700c7ff, brackets: [0x0431faff, 0x319331ff, 0x7b3814ff] },
  { dark: true, predefined: 0xff00ffff, brackets: [0xffd700ff, 0xda70d6ff, 0x179fffff] },
];

for (const { dark, predefined, brackets } of palettes) {
  test(`SQL colors match the inherited ${dark ? 'vs-dark' : 'vs'} theme`, () => {
    for (const dialect of ['sql', 'mysql', 'pgsql']) {
      const text = 'mAx(total) JOIN count(*)';
      const painted = colorRanges(text, dialect, dark);
      assert.deepEqual(
        painted.map(({ start, end }) => text.slice(start, end)),
        ['mAx', '(', ')', 'JOIN', 'count', '(', '*', ')'],
      );
      const first = brackets[0];
      assert.deepEqual(
        painted.map((p) => p.colorRgba),
        [predefined, first, first, 0x778899ff, predefined, first, 0x778899ff, first],
      );
    }
  });

  test(`SQL nested colors skip quoted text and comments in ${dark ? 'dark' : 'light'} mode`, () => {
    const text = "('🍋)' (/* ) */( (x) -- (\n ))) ()";
    const parens = colorRanges(text, 'sql', dark).filter((p) => /^[()]$/.test(text.slice(p.start, p.end)));
    const [a, b, c] = brackets;
    assert.deepEqual(
      parens.map((p) => p.colorRgba),
      [a, b, c, a, a, c, b, a, a, a],
    );
    const unmatched = colorRanges(')()', 'sql', dark);
    assert.deepEqual(
      unmatched.map((p) => p.colorRgba),
      [0xff1212cc, a, a],
    );
  });
}

test('SQL highlighting is bounded and does not recolor non-SQL input', () => {
  assert.equal(colorRanges('('.repeat(100000), 'sql', true).length, 512);
  assert.deepEqual(colorRanges('COUNT(*)', 'plaintext', true), []);
  assert.deepEqual(colorRanges('"sum(*)"', 'json', true), [{ start: 0, end: 8, colorRgba: 0xce9178ff }]);
});
