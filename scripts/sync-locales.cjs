// Read the same composed dictionaries as the Electron application. This script
// requires the reference checkout's development dependencies only when syncing.
const { createRequire } = require('node:module');
const fs = require('node:fs');
const path = require('node:path');
const reference = path.resolve(process.argv[2] || path.join(__dirname, '../../netcatty'));
const fromReference = createRequire(path.join(reference, 'package.json'));
fromReference('tsx/cjs');
const { SUPPORTED_UI_LOCALES } = fromReference('./infrastructure/config/i18n.ts');
const destination = path.join(__dirname, '../crates/netcatty-ui/assets/locales');
for (const { id } of SUPPORTED_UI_LOCALES) {
  const { default: messages } = fromReference('./application/i18n/locales/' + id + '.ts');
  const entries = Object.entries(messages).sort(([a], [b]) => a < b ? -1 : Number(a > b));
  if (entries.some(([, value]) => typeof value !== 'string')) throw Error('Invalid message in ' + id);
  fs.writeFileSync(path.join(destination, id + '.json'), JSON.stringify(Object.fromEntries(entries), null, 2) + '\n');
  console.log(id, entries.length);
}
