import { existsSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { runFieldProbe } from './field-reference.mjs';

// Accept both standalone references and the shared bilingual fixture root.
const parent = process.env.NETCATTY_BASELINE_OUT;
const refs = process.argv.slice(2);
await runFieldProbe('search', {
  parent: parent ? resolve(parent) : undefined,
  inputs: refs.flatMap(ref => existsSync(join(ref, 'locale.txt'))
    ? [ref] : ['en', 'zh-CN'].map(lang => join(ref, lang))),
  sourceRoot: ref => existsSync(join(ref, 'monitor.revision')) ? ref : dirname(ref),
});
