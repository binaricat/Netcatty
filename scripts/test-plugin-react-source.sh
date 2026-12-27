#!/usr/bin/env bash
# Source compatibility smoke test. No writes to plugin checkouts or user profiles.
set -euo pipefail
cd "$(dirname "$0")/.."
sdk_root="${NETCATTY_HOST_ROOT:-$PWD}"
keep="${NETCATTY_KEEP_TEST_PACKAGES:-0}"
if [[ "$keep" != 0 && "$keep" != 1 ]]; then
    echo "NETCATTY_KEEP_TEST_PACKAGES must be 0 or 1" >&2
    exit 2
fi
if [[ "$keep" == 1 && "${NETCATTY_SOURCE_BUILD_MODE:---release}" != --release ]]; then
    echo "Only --release test packages can be retained" >&2
    exit 2
fi
probe="$sdk_root/packages/plugin-sdk/experiments/react-source/build.mjs"
mkdir -p target
work="$(mktemp -d "$PWD/target/plugin-source.XXXXXXXX")"
trap 'rm -rf "$work"' EXIT
export NETCATTY_SOURCE_PACKAGES="$work"

check_source() {
    local name="$1" rev="$2" repo="$PWD/../netcatty-$1-plugin" project="$work/$1"
    printf '%s %s\n' "$name" "$rev" >> "$work/sources.txt"
    mkdir "$project"
    git -C "$repo" archive "$rev" | tar -xf - -C "$project"
    (cd "$project" && npm ci --prefer-offline --ignore-scripts --no-audit --no-fund)
    node "$probe" "$project" "$work/$name.ncpkg" "${NETCATTY_SOURCE_BUILD_MODE:---release}"
    git -C "$repo" archive "$rev" src assets netcatty.plugin.json | python3 -c '
import pathlib, sys, tarfile
root = pathlib.Path(sys.argv[1])
expected = set()
with tarfile.open(fileobj=sys.stdin.buffer, mode="r|") as archive:
    for entry in archive:
        if entry.isdir():
            continue
        path = root / entry.name
        if not entry.isfile() or path.is_symlink() or not path.is_file() or archive.extractfile(entry).read() != path.read_bytes():
            raise SystemExit("Unexpected source change: " + entry.name)
        expected.add(path)
for folder in [root / "src", root / "assets"]:
    if folder.is_symlink():
        raise SystemExit("Unexpected source link: " + str(folder))
    for path in folder.rglob("*"):
        if path.is_symlink() or (not path.is_dir() and path not in expected):
            raise SystemExit("Unexpected source addition: " + str(path.relative_to(root)))
print(root.name, len(expected), "original source, asset and manifest files verified")
' "$project"
}

check_source database cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad
check_source monitor d2fa46fc8c50318e1898b60d85cb168e7276d01b

if [[ "$keep" == 1 ]]; then
    python3 -B scripts/plugin-baseline/test-packages.py stage "$work"
fi

if [[ -z "${NETCATTY_TEST_BINARY:-}" ]]; then
    NETCATTY_TEST_BINARY="$(CARGO_NET_OFFLINE=true python3 -B scripts/dev-macos.py test --offline --print-test-binary | tail -1)"
fi
unset NETCATTY_PARALLEL_COLD_START
rounds="${NETCATTY_STARTUP_ROUNDS:-0}"
if [[ ! "$rounds" =~ ^([0-9]|[1-9][0-9]|100)$ ]]; then
    echo "NETCATTY_STARTUP_ROUNDS must be between 0 and 100" >&2
    exit 2
fi
for ((round=1; round<=rounds; round++)); do
    echo "Parallel cold start $round/$rounds"
    NETCATTY_PARALLEL_COLD_START=1 "$NETCATTY_TEST_BINARY" --ignored \
        shell::plugin_settings_tests::react_source::original_ --test-threads=2 | tee "$work/startup"
    grep -q 'test result: ok. 2 passed;' "$work/startup"
done
"$NETCATTY_TEST_BINARY" --ignored shell::plugin_settings_tests::react_source:: --test-threads=2 | tee "$work/results"
grep -q 'test result: ok. 4 passed;' "$work/results"
"$NETCATTY_TEST_BINARY" --ignored shell::plugin_settings_tests::source_drag:: --test-threads=1 | tee "$work/drag"
grep -q 'test result: ok. 2 passed;' "$work/drag"
"$NETCATTY_TEST_BINARY" --ignored shell::plugin_settings_tests::source_focus:: --test-threads=1 | tee "$work/focus"
grep -q 'test result: ok. 16 passed;' "$work/focus"
"$NETCATTY_TEST_BINARY" --ignored shell::plugin_settings_tests::source_connection:: --test-threads=1 | tee "$work/connection"
grep -q 'test result: ok. 1 passed;' "$work/connection"
# The three clipboard/model controls reproduce original plugin behavior.
# The repaired package gate checks the corrected behavior separately.
NETCATTY_DICTIONARY_CONTROL=1 "$NETCATTY_TEST_BINARY" --ignored shell::plugin_settings_tests::source_sample:: --test-threads=1 | tee "$work/sample"
grep -q 'test result: ok. 7 passed;' "$work/sample"
# Import, export after a restart, then read the bundle in a fresh profile.
transfer_root="$(mktemp -d "$work/transfer.XXXXXXXX")"
for phase in import export restore; do
    NETCATTY_TRANSFER_ROOT="$transfer_root" NETCATTY_TRANSFER_PHASE="$phase" \
        "$NETCATTY_TEST_BINARY" --ignored --exact \
        shell::plugin_settings_tests::source_live::cold_drafts::connections::original_connection_transfer \
        --test-threads=1 | tee "$work/transfer-$phase"
    grep -q 'test result: ok. 1 passed;' "$work/transfer-$phase"
done
# Keep one private profile across two separate GPUI test processes.
for phase in save restore; do
    NETCATTY_DRAFT_PHASE="$phase" "$NETCATTY_TEST_BINARY" --ignored --exact \
        shell::plugin_settings_tests::source_live::cold_drafts::original_sqlite_cold_drafts \
        --test-threads=1 | tee "$work/drafts-$phase"
    grep -q 'test result: ok. 1 passed;' "$work/drafts-$phase"
done
NETCATTY_TEST_BINARY="$NETCATTY_TEST_BINARY" python3 -B scripts/plugin-baseline/db/sqlite-file.py
"$NETCATTY_TEST_BINARY" --ignored shell::plugin_settings_tests::source_popover:: --test-threads=1 | tee "$work/popover"
grep -q 'test result: ok. 1 passed;' "$work/popover"
# Include the original host cards and chart lifecycle with synthetic hosts.
monitor=shell::plugin_settings_tests::source_monitor::original_monitor_
"$NETCATTY_TEST_BINARY" --ignored "${monitor}empty_panel_lifecycle" \
    "${monitor}selects_only_the_shared_test_host" "${monitor}fleet_search_round_trip" \
    "${monitor}host_cards_pin_restore_and_remove" --test-threads=1 | tee "$work/monitor.log"
grep -q 'test result: ok. 4 passed;' "$work/monitor.log"
# Exercise the original page, a local model fixture, explicit approvals and
# the same disposable package. Do not use a user's key or data for these tests.
NETCATTY_DATABASE_NCPKG="$work/database.ncpkg" "$NETCATTY_TEST_BINARY" --ignored \
    sqlite_bi_in_a_gpui_window database_sidebar_follows_the_active_plugin_page \
    --test-threads=1 | tee "$work/assistant"
grep -q 'test result: ok. 2 passed;' "$work/assistant"

if [[ "${NETCATTY_MONITOR_LOOPBACK:-0}" == 1 ]]; then
    node scripts/plugin-baseline/monitor/compare-loopback.mjs "$sdk_root" "$work" "$NETCATTY_TEST_BINARY"
fi

# Explicit opt-in only. This runs the pinned read-only macOS metrics command.
if [[ "${NETCATTY_MONITOR_LIVE_MACOS:-0}" == 1 ]]; then
    node scripts/plugin-baseline/monitor/live-macos.mjs "$sdk_root" "$work" "$NETCATTY_TEST_BINARY"
fi

# Nothing leaves the disposable profile until all requested checks have passed.
if [[ "$keep" == 1 ]]; then
    python3 -B scripts/plugin-baseline/test-packages.py retain "$work"
fi
