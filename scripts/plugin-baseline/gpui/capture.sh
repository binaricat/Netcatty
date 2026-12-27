#!/usr/bin/env bash
# Isolated two-plugin capture. Requires macOS, Metal, and the sibling SDK build.
set -euo pipefail
cd "$(dirname "$0")/../../.."
[[ "$(uname -s)" == Darwin ]] || { echo "Requires macOS Metal" >&2; exit 1; }

sdk="${NETCATTY_HOST_ROOT:-$PWD}"
mode="${NETCATTY_BASELINE_LOCALE:-en}"
plugins=(database monitor)
stages=(home dialog)
if [[ "${NETCATTY_BASELINE_FORMS:-}" == 1 ]]; then plugins=(database); fi
if [[ "${NETCATTY_BASELINE_SAMPLE:-}" == 1 ]]; then
    [[ "${NETCATTY_BASELINE_FORMS:-}" != 1 ]] || { echo "Choose either forms or sample" >&2; exit 2; }
    plugins=(database)
    stages=(home connected query)
fi
if [[ "${NETCATTY_BASELINE_CHART:-}" == 1 ]]; then
    [[ ${#plugins[@]} == 2 ]] || { echo "Choose only one database scenario" >&2; exit 2; }
    plugins=(database)
    stages=(home connected query result chart filter dashboard)
fi
if [[ "${NETCATTY_BASELINE_SCROLLBARS:-}" == 1 ]]; then
    [[ "${NETCATTY_BASELINE_CHART:-}" == 1 ]] || { echo "Scrollbar gestures require the dashboard"; exit 2; }
    stages+=(scroll-enter scroll-thumb scroll-drag scroll-leave)
fi
if [[ "${NETCATTY_BASELINE_TOOLS:-}" == 1 ]]; then
    [[ ${#plugins[@]} == 2 ]] || { echo "Choose only one database scenario" >&2; exit 2; }
    plugins=(database)
    stages=(home tools history restored)
fi
if [[ "${NETCATTY_BASELINE_CONTEXT:-}" == 1 ]]; then
    [[ ${#plugins[@]} == 2 ]] || { echo "Choose only one database scenario" >&2; exit 2; }
    plugins=(database)
    stages=(home connected customers outside reopened escape)
fi
if [[ "${NETCATTY_BASELINE_FLEET:-}" == 1 ]]; then
    [[ ${#plugins[@]} == 2 ]] || { echo "Choose only one capture scenario" >&2; exit 2; }
    plugins=(monitor)
    stages=(home dialog cards table compare wallboard detail widgets processes services network health alerts paused resumed)
fi
case "$mode" in
    en) languages=(en); suffix="" ;;
    zh-CN) languages=(zh-CN); suffix="-zh-CN" ;;
    both) languages=(en zh-CN); suffix="-both" ;;
    *) echo "Expected NETCATTY_BASELINE_LOCALE=en, zh-CN or both" >&2; exit 2 ;;
esac
out="${NETCATTY_BASELINE_OUT:-$PWD/target/gpui-baseline$suffix}"
destination() {
    if [[ $mode == both ]]; then echo "$out/$1"; else echo "$out"; fi
}
for lang in "${languages[@]}"; do
    folder="$(destination "$lang")"
    if [[ -e "$folder/gpui.json" ]]; then
        node -e '
          const data = JSON.parse(require("node:fs").readFileSync(process.argv[1]));
          if (!data.records.every(r => r.locale === process.argv[2]))
            throw Error("Use separate capture directories for each language");
        ' "$folder/gpui.json" "$lang"
    fi
done
node -e 'const [major,minor]=process.versions.node.split(".").map(Number); if(major<24 || major===24 && minor<19) throw Error("V1 database requires Node 24.19 or higher")'
mkdir -p target "$out"
work="$(mktemp -d "$PWD/target/native-capture.XXXXXXXX")"
trap 'rm -rf "$work"' EXIT

export NETCATTY_BASELINE_EPOCH_MS=1797681600000 TZ=UTC SEED=0
export NETCATTY_SOURCE_PACKAGES="$work" NETCATTY_BASELINE_OUT="$work"
pack() {
    local name="$1" rev="$2" project="$work/$1"
    mkdir "$project"
    git -C "$PWD/../netcatty-$name-plugin" archive "$rev" | tar -xf - -C "$project"
    (cd "$project" && npm ci --prefer-offline --ignore-scripts --no-audit --no-fund)
    if [[ "${NETCATTY_BASELINE_FLEET:-}" == 1 ]]; then
        # Keep all stock imports relative and untouched within this test copy.
        mv "$project/src" "$project/stock"
        mkdir "$project/src"
        mv "$project/stock" "$project/src/stock"
        cp scripts/plugin-baseline/monitor/fleet-entry.tsx "$project/src/index.tsx"
        cp scripts/plugin-baseline/monitor/fleet.mjs "$project/src/"
    fi
    node "$sdk/packages/plugin-sdk/experiments/react-source/build.mjs" "$project" "$work/$name.ncpkg"
}
if [[ ${plugins[0]} == database ]]; then
    pack database cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad
fi
if [[ ${#plugins[@]} == 2 || ${plugins[0]} == monitor ]]; then
    pack monitor d2fa46fc8c50318e1898b60d85cb168e7276d01b
fi

binary="${NETCATTY_TEST_BINARY:-}"
if [[ -z "$binary" ]]; then
    binary="$(CARGO_NET_OFFLINE=true python3 -B scripts/dev-macos.py test --offline --print-test-binary | tail -1)"
fi
# Both locales use the same two package archives in a bilingual run.
for lang in "${languages[@]}"; do
    export NETCATTY_BASELINE_LOCALE="$lang"
    folder="$(destination "$lang")"
    mkdir -p "$folder"
    suffix=""
    if [[ "$lang" != en ]]; then suffix="-$lang"; fi
    for plugin in "${plugins[@]}"; do
        for width in 1100 760; do
            for theme in light dark; do
                echo "Capturing $plugin ($NETCATTY_BASELINE_LOCALE) at $width x 760 ($theme)"
                NETCATTY_BASELINE_PLUGIN="$plugin" NETCATTY_BASELINE_WIDTH="$width" NETCATTY_BASELINE_THEME="$theme" \
                    "$binary" --ignored native_plugin_viewport --test-threads=1
                for stage in "${stages[@]}"; do
                    test -s "$work/$plugin-$stage-$width-$theme$suffix.png"
                done
            done
        done
    done
    node scripts/plugin-baseline/gpui/manifest.mjs "$work"
    if [[ "${NETCATTY_BASELINE_EXPORT:-}" == 1 && "${NETCATTY_BASELINE_CHART:-}" == 1 ]]; then
        mv "$work"/export-*.svg "$folder/"
    fi
    mv "$work"/*.png "$work/gpui.json" "$folder/"
done
if [[ "$mode" == both ]]; then
    node scripts/plugin-baseline/gpui/check-locales.mjs "$out"
fi
