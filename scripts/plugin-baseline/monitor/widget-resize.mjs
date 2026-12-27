import { dirname, join, resolve } from 'node:path';
import { runFieldProbe } from './field-reference.mjs';
const source = resolve(process.argv[2]);
await runFieldProbe('widget-resize', {
  parent: process.env.NETCATTY_BASELINE_OUT,
  inputs: ['en', 'zh-CN'].map(locale => join(source, locale)),
  sourceRoot: dirname,
});
