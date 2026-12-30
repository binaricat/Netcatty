// Extract the first-party search dictionary from the Electron app's installed pinyin-pro.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const pkg = path.resolve(process.argv[2] || '../netcatty', 'node_modules/pinyin-pro');
const dist = fs.readFileSync(path.join(pkg, 'dist/index.mjs'), 'utf8');
const { map, DICT2, DICT3, DICT4, DICT5, NumberDict, pinyin } = await import(
  'data:text/javascript;base64,' + Buffer.from(dist + '\nexport { map, DICT2, DICT3, DICT4, DICT5, NumberDict };').toString('base64')
);
const table = new Map();
for (const words of Object.values(map)) {
  for (const word of words) table.set(word, 13);
}
for (const word of Object.keys(NumberDict)) table.set(word, 12);
for (const dict of [DICT2, DICT3, DICT4, DICT5]) {
  for (const word of Object.keys(dict)) table.set(word, 8);
}
const lines = [...table.keys()].sort().map(word => {
  const syllables = pinyin(word, { toneType: 'none', type: 'array' });
  return [word, table.get(word), syllables.join(' ')].join('\t');
});
const out = path.resolve(here, '../crates/netcatty-domain/assets/pinyin');
fs.mkdirSync(out, { recursive: true });
fs.writeFileSync(path.join(out, 'search.tsv'), lines.join('\n') + '\n');
fs.copyFileSync(path.join(pkg, 'LICENSE'), path.join(out, 'LICENSE'));
console.log(lines.length + ' entries');
