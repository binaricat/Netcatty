#!/usr/bin/env bash
# Use fresh test profiles, no database connection, and a pinned V1 picker recording.
set -euo pipefail
[[ $# == 3 && -x "$1" && -f "$2/database.ncpkg" && -f "$3/en/database/light/05-picker-4.json" ]] || {
  echo "Usage: $0 TEST_BINARY PACKAGES PICKER_REFERENCE" >&2; exit 2;
}
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
out="$(mktemp -d "$root/target/plugin-baseline/pager-check.XXXXXXXX")"
echo "$out"
shasum -a 256 "$1" "$2/database.ncpkg" > "$out/inputs.sha256"
export NETCATTY_SOURCE_PACKAGES="$2" NETCATTY_PICKER_KEYS=1 NETCATTY_BASELINE_PLUGIN=database
export NETCATTY_BASELINE_EPOCH_MS=1797681600000 TZ=UTC SEED=0
node "$here/icons-reference.mjs" "$root/target/v1-design/database" "$3" "$out/reference" --pager > "$out/reference.log" 2>&1
for locale in en zh-CN; do
  for width in 760 1100; do
    for theme in light dark; do
      export NETCATTY_BASELINE_LOCALE="$locale" NETCATTY_BASELINE_WIDTH="$width" NETCATTY_BASELINE_THEME="$theme"
      export NETCATTY_BASELINE_OUT="$out/$locale-$width-$theme"
      mkdir "$NETCATTY_BASELINE_OUT"
      log="$NETCATTY_BASELINE_OUT/test.log"
      /usr/bin/leaks --atExit -- "$1" --ignored --nocapture --test-threads=1 native_plugin_viewport > "$log" 2>&1 || {
        grep -E 'panicked|test result:|total leaked bytes|ROOT (LEAK|CYCLE)' "$log" | head -12 | cut -c1-160
        exit 1;
      }
      grep -Fq 'test result: ok. 1 passed;' "$log"
      grep -Fq 'pager released input' "$log"
      grep -E '^Process [0-9]+: 0 leaks for 0 total leaked bytes\.$' "$log"
    done
  done
done
node - "$out" <<'JS'
const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const out = process.argv[2];
for (const language of ['en', 'zh-CN']) {
  const cases = JSON.parse(readFileSync(out+'/reference/'+language+'/pager.json'));
  assert.equal(cases.length,4);
  for (const width of [760,1100]) for (const theme of ['light','dark']) {
    const {trace} = cases.find(row => row.language===language && row.width===width && row.theme===theme);
    const pages = trace.filter(row=>row.action.startsWith('page-')).map(row=>Number(row.action.at(-1)));
    assert.deepEqual(pages,[1,2,3,4,3,2,1]);
    assert.equal(trace.find(row=>row.action==='shift-Tab').active,'prev');
    assert.equal(trace.at(-1).active,'next');
    const log = readFileSync(out+'/'+language+'-'+width+'-'+theme+'/test.log','utf8');
    const actual = Array.from(log.matchAll(/pager reached (\d+)/g), m=>Number(m[1]));
    assert.deepEqual(actual,[...pages,2]);
  }
}
console.log('All 8 keyboard traversals matched. Closing released each search field.');
JS
