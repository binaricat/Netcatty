#!/usr/bin/env bash
# Assemble only disposable copies. All three hosts, measurements and storage
# are the same fakes as the fleet comparison. Mirror actual threshold writes
# to the temporary test profile so a re-render cannot stand in for a save.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
host="${NETCATTY_HOST_ROOT:-$root}"
out="$1"
src=$(mktemp -d "$out/fleet.XXXXXXXX")
trap 'rm -rf "$src"' EXIT
git -C "${MONITOR_REPO:-$root/../netcatty-monitor-plugin}" archive d2fa46fc8c50318e1898b60d85cb168e7276d01b | tar -xf - -C "$src"
(cd "$src" && npm ci --offline --ignore-scripts --no-audit --no-fund)
mkdir "$out/source-monitor"
cp -R "$src/src" "$src/package.json" "$out/source-monitor/"
mv "$src/src" "$src/stock"
mkdir "$src/src"
mv "$src/stock" "$src/src/stock"
cp "$here/fleet.mjs" "$src/src/"
node --input-type=module - "$here/fleet-entry.tsx" "$src/src/index.tsx" <<'JS'
import { readFileSync, writeFileSync } from 'node:fs';
import assert from 'node:assert/strict';
const entry=readFileSync(process.argv[2],'utf8');
const set='set: async (key, value) => storage.set(key, structuredClone(value)),';
assert.equal(entry.split(set).length,2);
writeFileSync(process.argv[3],entry.replace('const storage = new Map();','const storage = new Map(); let count = 0;')
  .replace(set,`set: async (key, value) => {
    storage.set(key, structuredClone(value));
    if (key === 'monitor:thresholds') await ctx.storage.set('rule-write', {count:++count,value});
  },`));
JS
node "$host/packages/plugin-sdk/experiments/react-source/build.mjs" "$src" "$out/monitor.ncpkg"
mv "$src/node_modules" "$out/source-monitor/node_modules"
