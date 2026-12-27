#!/bin/bash
set -eu
here="$PWD/scripts/plugin-baseline/typography"
electron="$PWD/../netcatty"
export PATH="$PWD/target/node-baseline:$PATH"
out=$(mktemp -d "$PWD/target/plugin-baseline/type.XXXXXX")
echo "$out"
node "$PWD/packages/plugin-sdk/experiments/react-source/build.mjs" "$here" "$out/typography.ncpkg"
for theme in light dark; do
  NETCATTY_SOURCE_PACKAGES="$out" NETCATTY_BASELINE_OUT="$out" NETCATTY_BASELINE_PLUGIN=typography NETCATTY_BASELINE_WIDTH=760 NETCATTY_BASELINE_THEME="$theme" NETCATTY_BASELINE_LOCALE=en SEED=0 TZ=UTC \
    "${NETCATTY_TEST_BINARY:?set NETCATTY_TEST_BINARY to a GPUI test build}" --ignored --test-threads=1 --nocapture native_plugin_viewport
done
NODE_PATH="$electron/node_modules" "$electron/node_modules/.bin/esbuild" "$here/reference.tsx" --jsx=automatic --bundle --outfile="$out/reference.js" --define:process.env.NODE_ENV='"production"'
echo '<!doctype html><meta charset="utf-8"><link rel="stylesheet" href="reference.css"><style>html,body,#mount {height:100%;}</style><body style="margin:0;font-family:system-ui"><div id="mount"></div><script src="reference.js"></script>' > "$out/index.html"
mkdir "$out/profile"
"$electron/node_modules/.bin/electron" "$here/compare.cjs" "$out"
