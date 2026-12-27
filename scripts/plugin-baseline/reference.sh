#!/usr/bin/env bash
# Recreate reference captures from the pinned sources in a new output directory.
set -euo pipefail
cd "$(dirname "$0")/../.."
export NETCATTY_HOST_ROOT="${NETCATTY_HOST_ROOT:-$PWD/../netcatty}" TZ=UTC
export NETCATTY_BASELINE_LOCALE="${NETCATTY_BASELINE_LOCALE:-en}"
case "$NETCATTY_BASELINE_LOCALE" in
    en|zh-CN) ;;
    *) echo "Expected NETCATTY_BASELINE_LOCALE=en or zh-CN" >&2; exit 2 ;;
esac
base="$PWD/scripts/plugin-baseline"
mkdir -p target
out="$(mktemp -d "$PWD/target/plugin-reference.XXXXXXXX")"
echo "Evidence: $out"
echo "$NETCATTY_BASELINE_LOCALE" >"$out/locale.txt"
node -e 'const [major,minor]=process.versions.node.split(".").map(Number); if(major<24 || major===24 && minor<19) throw Error("V1 database requires Node 24.19 or higher")'
node -v >"$out/node.txt"
git -C "$NETCATTY_HOST_ROOT" rev-parse HEAD >"$out/host.txt"
for name in database monitor; do
    rev=cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad
    if [[ $name == monitor ]]; then rev=d2fa46fc8c50318e1898b60d85cb168e7276d01b; fi
    src="$out/source-$name"
    mkdir "$src"
    repo="$PWD/../netcatty-$name-plugin"
    echo "$rev" >"$out/$name.revision"
    git -C "$repo" archive "$rev" | tar -xf - -C "$src"
    (
        cd "$src"
        find src assets -type f -print0 | xargs -0 shasum -a 256 > "$out/$name.sha256"
        npm ci --prefer-offline --ignore-scripts --no-audit --no-fund
        npm test > "$out/$name-test.log"
        npm run pack > "$out/$name-pack.log"
        npm run validate > "$out/$name-validate.log"
    )
    if [[ $name == database ]]; then
        node "$base/database-replay.mjs" "$src" "$out/$name"
    else
        for theme in light dark; do
            node --expose-gc "$base/monitor/replay.mjs" --source "$src" --locale "$NETCATTY_BASELINE_LOCALE" --theme "$theme" --out "$out/$name/$theme"
        done
    fi
    "${NETCATTY_VITE_NODE:-node}" "$NETCATTY_HOST_ROOT/scripts/plugin-react-baseline/build.mjs" "$src" "$out/$name" "$out/electron-$name"
    (cd "$src" && shasum -c "$out/$name.sha256" > "$out/$name-integrity.log")
    rm -rf "$src/node_modules"
done
node "$base/check-reference.mjs" "$out"
