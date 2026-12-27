#!/usr/bin/env bash
# Exercise a fresh copy of the stock SQLite demo in a temporary GPUI profile.
# No system clipboard, real hosts, file grants or existing databases are used.
set -euo pipefail
binary="${1:-${NETCATTY_TEST_BINARY:-}}"
[[ -x "$binary" ]] || { echo "usage: $0 TEST_BINARY" >&2; exit 2; }
root="$(cd "$(dirname "$0")/../../.." && pwd)"
mkdir -p "$root/target/plugin-baseline"
out="$(mktemp -d "$root/target/plugin-baseline/customer-rows.XXXXXXXX")"
echo "$out"
bash "$root/scripts/plugin-baseline/database/package.sh" "$out"
export NETCATTY_SOURCE_PACKAGES="$out"
# This script packages unmodified V1 sources with the current SDK.
export NETCATTY_SORTED_ROW_CONTROL=0 NETCATTY_STAGED_SORT_CONTROL=1
"$binary" --ignored --test-threads=1 --nocapture sqlite_sorted_row_event sqlite_staged_sort 2>&1 | tee "$out/sort.log"
grep -q 'test result: ok. 2 passed; 0 failed;' "$out/sort.log"
"$binary" --ignored --test-threads=1 --nocapture --exact \
  shell::plugin_settings_tests::source_rows::original_sqlite_customers_roundtrip 2>&1 | tee "$out/test.log"
grep -q 'test result: ok. 1 passed; 0 failed;' "$out/test.log"
"$binary" --ignored --test-threads=1 --nocapture --exact \
  shell::plugin_settings_tests::source_rows::menus::original_sqlite_column_menus 2>&1 | tee "$out/menus.log"
grep -q 'test result: ok. 1 passed; 0 failed;' "$out/menus.log"
"$binary" --ignored --test-threads=1 --nocapture --exact \
  shell::plugin_settings_tests::source_rows::create::original_sqlite_create_table_using_designer 2>&1 | tee "$out/create.log"
grep -q 'test result: ok. 1 passed; 0 failed;' "$out/create.log"
grep -Fq 'SQLite keys read back: id:0|caption:1|memo:0 / id->customers.id:NO ACTION' "$out/create.log"
# A short smoke run by default, with an opt-in 100+ round memory replay.
rounds="${NETCATTY_ROWS_ROUNDS:-2}"
if [[ "$rounds" == 2 ]]; then
  # Test both axes and edge handoff before the large-table edit. Keep
  # the memory replay below independent of the wide query result.
  NETCATTY_ROWS_WHEEL=1 "$binary" --ignored --test-threads=1 --nocapture --exact \
    shell::plugin_settings_tests::source_rows::original_sqlite_large_table_scroll_edit_and_release 2>&1 | tee "$out/large.log"
  grep -q 'test result: ok. 1 passed; 0 failed;' "$out/large.log"
else
  python3 -B - "$binary" "$out" "$root/scripts/plugin-baseline/gpui" "$rounds" <<'PYTHON'
import json
from pathlib import Path
import sys
binary, output, helpers, rounds = sys.argv[1:]
sys.path.insert(0, helpers)
from cycles import run
rounds = int(rounds)
if not (100 <= rounds <= 1000 and rounds % 10 == 0):
    raise ValueError("NETCATTY_ROWS_ROUNDS must be 2 or a multiple of ten between 100 and 1000")
out = Path(output)
result = run(binary, out, out, "database", "source_rows::original_sqlite_large_table_scroll_edit_and_release", rounds)
(out / "cycles.json").write_text(json.dumps([result], indent=2) + "\n", encoding="utf-8")
PYTHON
fi

# On macOS, independently inspect all four workflows after the shell's idle task
# has exited. Keep stack logging outside the RSS replay to avoid skewing it.
if [[ "${NETCATTY_ROWS_LEAKS:-0}" == 1 ]]; then
  NETCATTY_ROWS_WHEEL=1 NETCATTY_ROWS_ROUNDS=2 leaks --atExit -- "$binary" source_rows:: --ignored \
    --test-threads=1 --nocapture > "$out/leaks.log" 2>&1 || {
      tail -20 "$out/leaks.log" >&2
      exit 1
    }
  grep -q 'test result: ok. 6 passed; 0 failed;' "$out/leaks.log"
  grep -E '^Process [0-9]+: 0 leaks for 0 total leaked bytes\.' "$out/leaks.log"
fi
