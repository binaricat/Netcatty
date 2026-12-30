#!/usr/bin/env bash
# Run after db/layer-reference.mjs. All saves are isolated offline drafts.
set -euo pipefail
[[ $# == 3 && -x "$1" && -f "$2/database.ncpkg" && -d "$3/en/electron-database" ]] || {
    echo "Usage: $0 TEST_BINARY PACKAGES LAYERS_REFERENCE" >&2; exit 2;
}
root="$(cd "$(dirname "$0")/../../.." && pwd)"
out="$(mktemp -d "$root/target/plugin-baseline/layers-check.XXXXXXXX")"
echo "$out"
shasum -a 256 "$1" "$2/database.ncpkg" "$3"/{en,zh-CN}/electron-database/electron.json > "$out/inputs.sha256"
export NETCATTY_SOURCE_PACKAGES="$2" NETCATTY_DB_LAYERS=1 NETCATTY_BASELINE_PLUGIN=database
export NETCATTY_BASELINE_EPOCH_MS=1797681600000 TZ=UTC SEED=0
for locale in en zh-CN; do
  for width in 760 1100; do
    for theme in light dark; do
      export NETCATTY_BASELINE_LOCALE="$locale" NETCATTY_BASELINE_WIDTH="$width" NETCATTY_BASELINE_THEME="$theme"
      export NETCATTY_BASELINE_OUT="$out/$locale-$width-$theme"
      mkdir "$NETCATTY_BASELINE_OUT"
      log="$NETCATTY_BASELINE_OUT/test.log"
      "$1" --ignored --test-threads=1 --nocapture native_plugin_viewport > "$log" 2>&1 || {
        tail -15 "$log" | cut -c1-160; exit 1;
      }
      grep -q 'test result: ok. 1 passed;' "$log"
      grep -Fq 'layers: palette intercepted scroll and click' "$log"
      grep -Fq 'layers: saved twice through overlapping notice' "$log"
      echo "$locale $width $theme passed"
    done
  done
done
node - "$3" "$out" <<'JS'
const assert = require('node:assert/strict');
const fs = require('node:fs');
const [ref, out] = process.argv.slice(2);
for (const locale of ['en','zh-CN']) {
  const dir = ref + '/' + locale + '/electron-database';
  const {records} = JSON.parse(fs.readFileSync(dir + '/electron.json'));
  for (const width of [760,1100]) for (const theme of ['light','dark']) {
    for (const key of ['03-form','04-covered','05-notice']) {
      const name = theme + '-' + width + '-' + key + '.png';
      const row = records.find(x => x.name === name);
      assert.equal(row.locale,locale);
      if (key === '03-form') assert.ok(row.layer.offset > 0);
      else {
        assert.equal(row.layer.offset,0);
        assert.deepEqual(row.layer.clicks,[true]);
      }
      const stage = key.slice(3);
      const frame = 'database-' + stage + '-' + width + '-' + theme + (locale==='en'?'':'-zh-CN') + '.png';
      assert.ok(fs.statSync(dir + '/' + name).size);
      assert.ok(fs.statSync(out + '/' + [locale,width,theme].join('-') + '/' + frame).size);
    }
  }
}
console.log('All 8 combinations matched the Electron scroll and click behavior.');
JS
