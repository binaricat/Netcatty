#!/usr/bin/env bash
# Run in a clean test profile. No credentials, existing settings, or network.
set -euo pipefail
[[ $# == 3 && -x $1 && -s $2/database.ncpkg && -s $3/en/electron-database/electron.json ]] || {
    echo "usage: $0 TEST_BINARY PACKAGES WORKBENCH_REFERENCE" >&2; exit 2;
}
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
host="${NETCATTY_HOST_ROOT:-$root/../netcatty}"
out=$(mktemp -d "$root/target/plugin-baseline/workbench-states.XXXXXXXX")
echo "$out"
shasum -a 256 "$1" "$2/database.ncpkg" "$3"/{en,zh-CN}/electron-database/electron.json > "$out/inputs.sha256"
export NETCATTY_BASELINE_PLUGIN=database NETCATTY_SOURCE_PACKAGES="$2"
export NETCATTY_BASELINE_EPOCH_MS=1797681600000 TZ=UTC SEED=0
for locale in en zh-CN; do
    for width in 760 1100; do
        for theme in light dark; do
            export NETCATTY_BASELINE_LOCALE="$locale" NETCATTY_BASELINE_WIDTH="$width" NETCATTY_BASELINE_THEME="$theme"
            export NETCATTY_BASELINE_OUT="$out/$locale-$width-$theme"
            mkdir "$NETCATTY_BASELINE_OUT"
            for route in live graph; do
                live=0; graph=0
                if [[ $route == live ]]; then live=1; else graph=1; fi
                log="$NETCATTY_BASELINE_OUT/$route.log"
                NETCATTY_BASELINE_SYNTHETIC="$graph" NETCATTY_BASELINE_CHART="$live" NETCATTY_BASELINE_LIVE_LOCALE="$live" \
                    "$1" --ignored --test-threads=1 --nocapture native_plugin_viewport > "$log" 2>&1 || {
                      tail -15 "$log"|cut -c1-190;exit 1;
                    }
                grep -q 'test result: ok. 1 passed;' "$log"
                echo "$locale $width $theme $route passed"
            done
        done
    done
done
env -u ELECTRON_RUN_AS_NODE "$host/node_modules/.bin/electron" "$here/workbench-states.cjs" "$3" "$out"
