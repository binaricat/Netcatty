#!/usr/bin/env bash
# Replay only the built-in demo database in a disposable application profile.
set -euo pipefail
binary="${1:?GPUI test executable}"
packages="${2:?directory containing database.ncpkg}"
[[ -x "$binary" && -f "$packages/database.ncpkg" ]]
root="$(cd "$(dirname "$0")/../../.." && pwd)"
out="$(mktemp -d "$root/target/plugin-baseline/bi-restart.XXXXXXXX")"
echo "$out"
shasum -a 256 "$binary" "$packages/database.ncpkg" > "$out/inputs.sha256"
export NETCATTY_SOURCE_PACKAGES="$packages" NETCATTY_BASELINE_PLUGIN=database
export NETCATTY_BI_RESTART=1 SEED=0
export NETCATTY_BI_SEED_MODEL=fixture
for locale in en zh-CN; do
  suffix=""
  if [[ "$locale" == zh-CN ]]; then suffix="-zh-CN"; fi
  for width in 760 1100; do
    for theme in light dark; do
      export NETCATTY_BASELINE_LOCALE="$locale" NETCATTY_BASELINE_WIDTH="$width" NETCATTY_BASELINE_THEME="$theme"
      export NETCATTY_BASELINE_OUT="$out/$locale-$width-$theme"
      mkdir "$NETCATTY_BASELINE_OUT"
      log="$NETCATTY_BASELINE_OUT/test.log"
      "$binary" --ignored --nocapture --test-threads=1 --exact \
        runtime::plugin_host_views::capture_tests::native_plugin_viewport > "$log" 2>&1 || {
        tail -18 "$log" | cut -c1-250; exit 1;
      }
      grep -Fq 'with enterprise 4, pro 1' "$log"
      grep -Fq 'restored chart filtered by slice and cleared' "$log"
      grep -Fq 'verified unpin in isolated storage' "$log"
      grep -Fq 'test result: ok. 1 passed;' "$log"
      for state in home connected changed tools restored scrolled filtered unpinned; do
        [[ -s "$NETCATTY_BASELINE_OUT/database-$state-$width-$theme$suffix.png" ]]
      done
      echo "$locale $width $theme passed"
    done
  done
done
