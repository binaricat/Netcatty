#!/usr/bin/env bash
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
mkdir -p "$root/target/plugin-baseline"
out="$(mktemp -d "$root/target/plugin-baseline/font-check.XXXXXXXX")"
echo "$out"
mkdir "$out/src"
cp "$here/main.rs" "$out/src/main.rs"
cat >"$out/Cargo.toml" <<'TOML'
[workspace]
[package]
name = "fontcheck"
edition = "2021"
version = "0.0.1"
[dependencies]
core-text = { path = "../../../vendor/core-text-21.0.0" }
core-foundation = "=0.10.1"
TOML
export CARGO_TARGET_DIR="$out/target"
cargo build --manifest-path "$out/Cargo.toml" --offline > "$out/build.log" 2>&1 || { tail -40 "$out/build.log"; exit 1; }
for family in .AppleSystemUIFont Helvetica; do
  log="$out/font-$family.log"
  /usr/bin/leaks --atExit -- "$out/target/debug/fontcheck" "$family" >"$log" 2>&1 || { tail -20 "$log"; exit 1; }
  grep -F "verified $family," "$log"
  grep -E '^Process [0-9]+: 0 leaks for 0 total leaked bytes\.$' "$log"
done

# Optional full window checks. A package directory may also contain the V1
# component fixture produced by db/graph-blur-check.sh (third argument).
if [[ $# != 0 ]]; then
  [[ -x "$1" && -f "$2/database.ncpkg" && -f "$2/monitor.ncpkg" ]] || exit 2
  export TZ=UTC SEED=0 NETCATTY_BASELINE_LOCALE=en NETCATTY_BASELINE_THEME=light
  export NETCATTY_SOURCE_PACKAGES="$2" NETCATTY_BASELINE_WIDTH=1100
  plugins=(database monitor)
  if [[ -n "${3:-}" ]]; then
    [[ -f "$3/graph.ncpkg" ]] || exit 2
    plugins+=(graph)
  fi
  for plugin in "${plugins[@]}"; do
    if [[ "$plugin" == graph ]]; then
      export NETCATTY_GRAPH_KEYBOARD=1 NETCATTY_GRAPH_BLUR=1 NETCATTY_BASELINE_WIDTH=640
      export NETCATTY_SOURCE_PACKAGES="$3"
    fi
    export NETCATTY_BASELINE_PLUGIN="$plugin" NETCATTY_BASELINE_OUT="$out/$plugin"
    mkdir "$NETCATTY_BASELINE_OUT"
    log="$out/$plugin.log"
    /usr/bin/leaks --atExit -- "$1" --ignored native_plugin_viewport --test-threads=1 --nocapture > "$log" 2>&1 || {
      grep -E 'panicked|test result:|total leaked bytes|ROOT (LEAK|CYCLE)' "$log" | head -12 | cut -c1-160
      exit 1
    }
    grep -F 'test result: ok. 1 passed;' "$log"
    if [[ "$plugin" == graph ]]; then grep -F 'graph callbacks sA sB sC sB sA, capture released' "$log"; fi
    grep -E '^Process [0-9]+: 0 leaks for 0 total leaked bytes\.$' "$log"
  done
fi
