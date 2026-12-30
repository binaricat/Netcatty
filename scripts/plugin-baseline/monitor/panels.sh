#!/usr/bin/env bash
# Run from GPUI: NETCATTY_PANEL_ROUNDS=100 bash scripts/plugin-baseline/monitor/panels.sh
# Add --cards to also require drawing, pinning, restoring and removing the selected host.
# NETCATTY_TEST_BINARY may point to an already-built UI test executable.
set -euo pipefail
case "$*" in
  ""|--cards) ;;
  *) echo "usage: $0 [--cards]" >&2; exit 2 ;;
esac
cd "$(dirname "$0")/../../.."
mkdir -p target/plugin-baseline
work="$(mktemp -d "$PWD/target/plugin-baseline/monitor-panels.XXXXXX")"
echo "Results in $work"
host="${NETCATTY_HOST_ROOT:-$PWD}"
rev=d2fa46fc8c50318e1898b60d85cb168e7276d01b
source="$work/source"
mkdir "$source"
git -C ../netcatty-monitor-plugin archive "$rev" | tar -xf - -C "$source"
echo "$rev" > "$work/revision"
(cd "$source" && npm ci --prefer-offline --ignore-scripts --no-audit --no-fund)
trap 'rm -rf "$source/node_modules"' EXIT

node "$host/packages/plugin-sdk/experiments/react-source/build.mjs" "$source" "$work/monitor.ncpkg"
for locale in en zh-CN; do
  for theme in light dark; do
    node --expose-gc scripts/plugin-baseline/monitor/replay.mjs --panels \
      --source "$source" --locale "$locale" --theme "$theme" --out "$work/$locale-$theme"
  done
done
git -C ../netcatty-monitor-plugin archive "$rev" | python3 -B -c '
from pathlib import Path
import sys, tarfile
with tarfile.open(fileobj=sys.stdin.buffer, mode="r|") as archive:
    for entry in archive:
        if entry.isfile() and archive.extractfile(entry).read() != (Path(sys.argv[1]) / entry.name).read_bytes():
            raise SystemExit("Pinned source changed: " + entry.name)
' "$source"

bin="${NETCATTY_TEST_BINARY:-}"
if [[ -z "$bin" ]]; then
  bin="$(CARGO_NET_OFFLINE=true python3 -B scripts/dev-macos.py test --offline --print-test-binary | tail -1)"
fi
export NETCATTY_SOURCE_PACKAGES="$work"
suite=shell::plugin_settings_tests::source_monitor::original_monitor_
"$bin" --ignored "${suite}empty_panel_lifecycle" "${suite}selects_only_the_shared_test_host" \
  --nocapture --test-threads=1 2>&1 | tee "$work/native.log"
grep -q 'test result: ok. 2 passed;' "$work/native.log"
if [[ "${1:-}" == "--cards" ]]; then
  "$bin" --ignored "${suite}host_cards_pin_restore_and_remove" --nocapture --test-threads=1 2>&1 | tee "$work/cards.log"
  grep -q 'test result: ok. 1 passed;' "$work/cards.log"
else
  echo 'Tested panel and sharing workflows only. To check host cards, rerun with --cards.'
fi
