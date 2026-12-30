#!/usr/bin/env bash
# Run only against original Database packages from package.sh. The test
# exits directly after opening Welcome and validating window teardown.
set -euo pipefail
[[ $# == 2 && -x "$1" && -f "$2/database.ncpkg" ]] || {
  echo "usage: $0 TEST_BINARY FIXTURE_DIRECTORY" >&2
  exit 2
}
export NETCATTY_SOURCE_PACKAGES="$2" NETCATTY_BASELINE_OUT="$2"
export NETCATTY_BASELINE_PLUGIN=database NETCATTY_WELCOME_A11Y=1
export NETCATTY_BASELINE_EPOCH_MS=1797681600000 TZ=UTC SEED=0
for locale in en zh-CN; do
  for width in 760 1100; do
    for theme in light dark; do
      export NETCATTY_BASELINE_LOCALE="$locale" NETCATTY_BASELINE_WIDTH="$width" NETCATTY_BASELINE_THEME="$theme"
      log="$2/welcome-$locale-$width-$theme.log"
      "$1" --ignored --test-threads=1 --nocapture native_plugin_viewport 2>&1 | tee "$log"
      grep -q 'test result: ok. 1 passed;' "$log"
    done
  done
done
