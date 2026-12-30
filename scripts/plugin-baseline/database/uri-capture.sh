#!/bin/sh
set -eu
: "${NETCATTY_SOURCE_PACKAGES:?Set NETCATTY_SOURCE_PACKAGES to the directory containing database.ncpkg}"
: "${1:?Supply GPUI test executable}"
: "${2:?Supply output directory}"
mkdir -p "$2"
out=$(mktemp -d "$2/uri-native.XXXXXX")
echo "$out"
export NETCATTY_BASELINE_PLUGIN=database NETCATTY_BASELINE_URI=1
for NETCATTY_BASELINE_LOCALE in en zh-CN; do
    NETCATTY_BASELINE_OUT="$out/$NETCATTY_BASELINE_LOCALE"
    mkdir -p "$NETCATTY_BASELINE_OUT"
    export NETCATTY_BASELINE_LOCALE NETCATTY_BASELINE_OUT
    for NETCATTY_BASELINE_WIDTH in 1100 760; do
        for NETCATTY_BASELINE_THEME in light dark; do
            export NETCATTY_BASELINE_WIDTH NETCATTY_BASELINE_THEME
            "$1" --ignored --test-threads=1 --nocapture native_plugin_viewport
            suffix=""
            if [ "$NETCATTY_BASELINE_LOCALE" != en ]; then suffix="-zh-CN"; fi
            test -s "$NETCATTY_BASELINE_OUT/database-uri-reopened-$NETCATTY_BASELINE_WIDTH-$NETCATTY_BASELINE_THEME$suffix.png"
        done
    done
done
