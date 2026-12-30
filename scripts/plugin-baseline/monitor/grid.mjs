// node scripts/plugin-baseline/monitor/grid.mjs "$REFERENCE/en" "$REFERENCE/zh-CN"
// Use the directory printed by monitor/reference.mjs. Native counterpart:
// NETCATTY_BASELINE_FLEET=1 NETCATTY_BASELINE_GRID_SORT=1 bash scripts/plugin-baseline/gpui/capture.sh
import { dirname, resolve } from 'node:path';
import { runFieldProbe } from './field-reference.mjs';

await runFieldProbe('grid', {
  sourceRoot: dirname,
  parent: process.env.NETCATTY_BASELINE_OUT ? resolve(process.env.NETCATTY_BASELINE_OUT) : undefined,
});
