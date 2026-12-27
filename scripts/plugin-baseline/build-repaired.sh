#!/usr/bin/env bash
# Build isolated comparison packages. Never overwrite installed or baseline packages.
set -euo pipefail
cd "$(dirname "$0")/../.."
sdk="${NETCATTY_HOST_ROOT:-$PWD}/packages/plugin-sdk"
probe="$sdk/experiments/react-source/build.mjs"
test -f "$probe"
work=$(mktemp -d "${TMPDIR:-/tmp}/netcatty-repaired.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
patches="$PWD/scripts/plugin-baseline"

prepare() {
    local name="$1" rev="$2" dir="$work/$1"
    shift 2
    mkdir "$dir"
    git -C "../netcatty-$name-plugin" archive "$rev" | tar -xf - -C "$dir"
    git -C "$dir" apply --check "$@"
    git -C "$dir" apply "$@"
    (cd "$dir" && npm ci --prefer-offline --ignore-scripts --no-audit --no-fund)
}

prepare database cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad \
    "$patches/db/mssql-unicode.patch" \
    "$patches/db/consul-community.patch" "$patches/db/chroma-upsert.patch" \
    "$patches/db/kafka-serial.patch" "$patches/db/pulsar-publish.patch" "$patches/db/sqlite-binding.patch" \
    "$patches/db/postgres-catalog.patch" "$patches/db/starrocks-catalog.patch" "$patches/db/series-query.patch" "$patches/db/warehouse-deps.patch"
git -C "$work/database" apply "$patches/db/mssql-collation.patch"
# Connection persistence extends the SQLite save and deletion handlers.
git -C "$work/database" apply "$patches/db/connection-options.patch"
git -C "$work/database" apply "$patches/db/connection-upgrade.patch"
git -C "$work/database" apply "$patches/db/connection-commit.patch"
git -C "$work/database" apply "$patches/db/cloud-connections.patch"
git -C "$work/database" apply "$patches/db/cloud-pages.patch"
git -C "$work/database" apply "$patches/db/warehouse-pages.patch"
git -C "$work/database" apply "$patches/db/d1-response.patch"
git -C "$work/database" apply "$patches/db/connection-import.patch"
git -C "$work/database" apply "$patches/db/transient-files.patch"
git -C "$work/database" apply "$patches/db/quick-open-grant.patch"
git -C "$work/database" apply "$patches/db/saved-password.patch"
git -C "$work/database" apply "$patches/db/password-reference.patch"
git -C "$work/database" apply "$patches/db/token-conflict.patch"
git -C "$work/database" apply "$patches/db/clipboard-outcome.patch"
git -C "$work/database" apply "$patches/db/model-exports.patch"
git -C "$work/database" apply "$patches/db/dictionary-tables.patch"
git -C "$work/database" apply "$patches/db/pending-reload.patch"
git -C "$work/database" apply "$patches/db/commit-guard.patch"
git -C "$work/database" apply "$patches/db/gauss-variant.patch"
git -C "$work/database" apply "$patches/db/vendor-import.patch"
git -C "$work/database" apply "$patches/db/import-identity.patch"
git -C "$work/database" apply "$patches/db/influx-columns.patch"
git -C "$work/database" apply "$patches/db/influx2-access.patch"
git -C "$work/database" apply "$patches/db/influx2-scope.patch"
git -C "$work/database" apply "$patches/db/influx2-catalog.patch"
git -C "$work/database" apply "$patches/db/influx2-discovery.patch"
git -C "$work/database" apply "$patches/db/sqlite-export.patch"
git -C "$work/database" apply "$patches/db/sqlite-save-revision.patch"
git -C "$work/database" apply "$patches/db/sqlite-disconnect.patch"
git -C "$work/database" apply "$patches/db/pending-tab-close.patch"
git -C "$work/database" apply "$patches/db/relational-disconnect.patch"
mkdir -p "$work/database/licenses"
cp "$work/database/node_modules/fflate/LICENSE" "$work/database/licenses/fflate.txt"
prepare monitor d2fa46fc8c50318e1898b60d85cb168e7276d01b "$patches/monitor/health-summary.patch" "$patches/monitor/log-order.patch" "$patches/monitor/dmesg.patch" "$patches/monitor/storage.patch" "$patches/monitor/fleet-averages.patch" "$patches/monitor/host-lifetime.patch"
git -C "$work/monitor" apply "$patches/monitor/darwin-logs.patch"
git -C "$work/monitor" apply "$patches/monitor/log-sources.patch"
git -C "$work/monitor" apply "$patches/monitor/diagnostic-export.patch"
git -C "$work/monitor" apply "$patches/monitor/reauthorize.patch"
git -C "$work/monitor" apply "$patches/monitor/platform-logs.patch"
git -C "$work/monitor" apply "$patches/monitor/process-selection.patch"
git -C "$work/monitor" apply "$patches/monitor/legacy-group.patch"
git -C "$work/monitor" apply "$patches/monitor/incomplete-host.patch"
git -C "$work/monitor" apply "$patches/monitor/binding-retry.patch"
git -C "$work/monitor" apply "$patches/monitor/card-actions.patch"
node "$patches/db/starrocks-catalog.mjs" "$work/database"
node "$patches/db/consul-namespace.mjs" "$work/database"
node "$patches/db/kafka-serial.mjs" "$work/database"
node "$patches/db/pulsar-publish.mjs" "$work/database"
node "$patches/monitor/log-order.mjs" "$sdk" "$work/monitor" fixed
node "$patches/monitor/health-summary.mjs" "$sdk" "$work/monitor" fixed
node "$patches/monitor/binding-retry.mjs" "$sdk" "$work/monitor" fixed

# npm test only discovers tests/*.test.ts, not nested driver suites.
(cd "$work/database" && node --test --import tsx tests/drivers/httpEnginesDriver.test.ts tests/drivers/neo4jMssqlDriver.test.ts tests/drivers/driversUnit.test.ts tests/ui/databaseWorkbench.test.ts)
for name in database monitor; do
    (cd "$work/$name" && npm test)
    node "$probe" "$work/$name" "$work/$name.ncpkg" --release
done
if [[ "${NETCATTY_UPGRADE_CHECKS:-0}" == 1 || "${NETCATTY_REPAIRED_CHECKS:-0}" == 1 ]]; then
    : "${NETCATTY_TEST_BINARY:?Set the GPUI test binary path for Monitor host lookup retry}"
    NETCATTY_SOURCE_PACKAGES="$work" "$NETCATTY_TEST_BINARY" --ignored --exact \
        shell::plugin_settings_tests::source_monitor::monitor_binding_retry \
        --nocapture --test-threads=1 | tee "$work/check-monitor-retry.log"
    grep -q 'test result: ok. 1 passed;' "$work/check-monitor-retry.log"
    NETCATTY_SOURCE_PACKAGES="$work" python3 -B "$patches/db/influx-columns.py" repaired
    NETCATTY_SOURCE_PACKAGES="$work" python3 -B "$patches/db/sqlite-file.py" --transaction-only
    NETCATTY_SOURCE_PACKAGES="$work" python3 -B "$patches/db/sqlite-file.py" --save-race-only
    NETCATTY_SOURCE_PACKAGES="$work" python3 -B "$patches/db/sqlite-file.py" --disconnect-only
    NETCATTY_SOURCE_PACKAGES="$work" NETCATTY_TAB_CLOSE_CONTROL="" "$NETCATTY_TEST_BINARY" --ignored --exact \
        shell::plugin_settings_tests::source_rows::sqlite_pending_tab_close \
        --nocapture --test-threads=1 | tee "$work/check-db-tab-close.log"
    grep -q 'test result: ok. 1 passed;' "$work/check-db-tab-close.log"
fi
if [[ "${NETCATTY_MONITOR_EXPORT_CHECKS:-0}" == 1 || "${NETCATTY_REPAIRED_CHECKS:-0}" == 1 ]]; then
    : "${NETCATTY_TEST_BINARY:?Set the GPUI test binary path for Monitor export checks}"
    NETCATTY_SOURCE_PACKAGES="$work" "$NETCATTY_TEST_BINARY" --ignored --exact \
        shell::plugin_settings_tests::source_monitor::monitor_snapshot_export \
        --nocapture --test-threads=1 | tee "$work/check-monitor-exports.log"
    grep -q 'test result: ok. 1 passed;' "$work/check-monitor-exports.log"
fi
if [[ "${NETCATTY_DATABASE_CLIPBOARD:-0}" == 1 || "${NETCATTY_REPAIRED_CHECKS:-0}" == 1 ]]; then
    : "${NETCATTY_TEST_BINARY:?Set the GPUI test binary path for Database clipboard checks}"
    NETCATTY_SOURCE_PACKAGES="$work" NETCATTY_DICTIONARY_CONTROL=0 NETCATTY_LARGE_SCHEMA_CONTROL=0 NETCATTY_FTS_CONTROL=0 \
        "$NETCATTY_TEST_BINARY" --ignored --test-threads=1 --nocapture \
        sqlite_dictionary_clipboard sqlite_table_name_clipboard sqlite_model_exports sqlite_dictionary_large_schema \
        sqlite_dictionary_unreadable_table | tee "$work/check-db-clipboard.log"
    grep -q 'test result: ok. 5 passed;' "$work/check-db-clipboard.log"
fi
if [[ "${NETCATTY_GAUSS_VARIANT:-0}" == 1 || "${NETCATTY_REPAIRED_CHECKS:-0}" == 1 ]]; then
    : "${NETCATTY_TEST_BINARY:?Set the GPUI test binary path for GaussDB handshake checks}"
    NETCATTY_SOURCE_PACKAGES="$work" python3 -B "$patches/db/gauss-variant.py"
fi
if [[ "${NETCATTY_DATABASE_SORT_CHECKS:-0}" == 1 || "${NETCATTY_REPAIRED_CHECKS:-0}" == 1 ]]; then
    : "${NETCATTY_TEST_BINARY:?Set the GPUI test binary path for table sort checks}"
    NETCATTY_SOURCE_PACKAGES="$work" NETCATTY_SORTED_ROW_CONTROL=0 NETCATTY_STAGED_SORT_CONTROL=0 \
        "$NETCATTY_TEST_BINARY" --ignored --test-threads=1 --nocapture \
        sqlite_sorted_row_event sqlite_staged_sort original_sqlite_customers_roundtrip | tee "$work/check-db-sort.log"
    grep -q 'test result: ok. 3 passed;' "$work/check-db-sort.log"
fi
if [[ "${NETCATTY_MSSQL_UNICODE:-0}" == 1 ]]; then
    : "${NETCATTY_TEST_BINARY:?Set the GPUI test binary path for the SQL Server grid}"
    NETCATTY_SOURCE_PACKAGES="$work" NETCATTY_COMMIT_CONTROL=0 python3 -B "$patches/db/mssql-unicode.py"
fi
# Offline connection transfer, including a second process sharing the source profile.
if [[ "${NETCATTY_TRANSFER_CHECKS:-0}" == 1 || "${NETCATTY_REPAIRED_CHECKS:-0}" == 1 ]]; then
    : "${NETCATTY_TEST_BINARY:?Set the GPUI test binary path for connection transfer checks}"
    transfer_root=$(mktemp -d "$work/transfer.XXXXXXXX")
    for phase in import export restore batch identity conflict cycles sql; do
        case "$phase" in
            batch|identity|conflict) test_name=connection_import_integrity ;;
            cycles) test_name=connection_file_cycles ;;
            sql) test_name=sql_file_cycles ;;
            *) test_name=original_connection_transfer ;;
        esac
        NETCATTY_SOURCE_PACKAGES="$work" NETCATTY_TRANSFER_ROOT="$transfer_root" NETCATTY_TRANSFER_PHASE="$phase" \
            "$NETCATTY_TEST_BINARY" --ignored --exact \
            "shell::plugin_settings_tests::source_live::cold_drafts::connections::$test_name" \
            --nocapture --test-threads=1 | tee "$work/check-$phase.log"
        grep -q 'test result: ok. 1 passed;' "$work/check-$phase.log"
    done
fi
# These tests require pinned server images and a local container runtime.
catalog=()
if [[ "${NETCATTY_GAUSS_CHECKS:-0}" == 1 ]]; then catalog+=(opengauss); fi
if [[ "${NETCATTY_DISTRIBUTED_PG_CHECKS:-0}" == 1 ]]; then catalog+=(kwdb cockroachdb); fi
if [[ "${NETCATTY_STARROCKS_CHECKS:-0}" == 1 ]]; then catalog+=(starrocks); fi
if (( ${#catalog[@]} )); then
    : "${NETCATTY_TEST_BINARY:?Set the GPUI test binary path for catalog checks}"
    (cd "$work/database" && NETCATTY_LIVE_NAVIGATOR=1 NETCATTY_DB_ROUNDS=100 \
        node --expose-gc --import tsx "$patches/db/check.mjs" "${catalog[@]}")
    NETCATTY_LIVE_NAVIGATOR=1 NETCATTY_SOURCE_PACKAGES="$work" \
        node "$patches/db/native.mjs" "${catalog[@]}"
fi
if [[ "${NETCATTY_INFLUX2_CHECKS:-0}" == 1 ]]; then
    : "${NETCATTY_INFLUXD:?Set the pinned Linux arm64 InfluxDB server path}"
    : "${NETCATTY_TEST_BINARY:?Set the GPUI test binary path for InfluxDB 2}"
    NETCATTY_INFLUX2_UNTARGETED=0 NETCATTY_INFLUX2_CATALOG= NETCATTY_INFLUX2_SCOPE= NETCATTY_SOURCE_PACKAGES="$work" node "$patches/db/influx2-live.mjs" repaired
    NETCATTY_INFLUX2_UNTARGETED=0 NETCATTY_INFLUX2_CATALOG= NETCATTY_INFLUX2_SCOPE=fixed NETCATTY_SOURCE_PACKAGES="$work" node "$patches/db/influx2-live.mjs" repaired
    NETCATTY_INFLUX2_UNTARGETED=0 NETCATTY_INFLUX2_CATALOG=fixed NETCATTY_INFLUX2_SCOPE=fixed NETCATTY_SOURCE_PACKAGES="$work" node "$patches/db/influx2-live.mjs" repaired
    NETCATTY_INFLUX2_UNTARGETED=1 NETCATTY_INFLUX2_CATALOG=fixed NETCATTY_INFLUX2_SCOPE=fixed NETCATTY_SOURCE_PACKAGES="$work" node "$patches/db/influx2-live.mjs" repaired
fi
if [[ "${NETCATTY_STARROCKS_CHECKS:-0}" == 1 ]]; then
    # Use a new database to verify the other stock route to the same grid.
    env -u NETCATTY_LIVE_NAVIGATOR NETCATTY_SOURCE_PACKAGES="$work" \
        node "$patches/db/native.mjs" starrocks
fi
# The live checks use only disposable loopback fixtures. Keep the exact
# source used for packaging available to the Monitor collector verifier.
if [[ "${NETCATTY_REPAIRED_CHECKS:-0}" == 1 ]]; then
    : "${NETCATTY_TEST_BINARY:?Set the GPUI test binary path for repaired checks}"
    export NETCATTY_SOURCE_PACKAGES="$work"
    python3 -B "$patches/db/sqlite-file.py" --check-release
    python3 -B "$patches/db/pulsar-retry.py"
fi
case "${NETCATTY_MONITOR_PROCESS_REUSE:-}" in
    ""|repaired|paused) ;;
    *) echo "Expected repaired or paused for Monitor process checks" >&2; exit 1 ;;
esac
if [[ "${NETCATTY_MONITOR_GRID_REPLAY:-}" == control ]]; then
    echo "Use the pre-fix SDK package for the grid control" >&2
    exit 1
fi
if [[ "${NETCATTY_REPAIRED_CHECKS:-0}" == 1 ]]; then
    export NETCATTY_MONITOR_GRID_REPLAY=fixed
fi
if [[ -n "${NETCATTY_MONITOR_GRID_REPLAY:-}" || -n "${NETCATTY_MONITOR_PROCESS_REUSE:-}" || "${NETCATTY_REPAIRED_CHECKS:-0}" == 1 || "${NETCATTY_MONITOR_LOG_RACE:-0}" == 1 || -n "${NETCATTY_MONITOR_KERNEL:-}" || "${NETCATTY_MONITOR_OUTAGE:-}" == repaired ]]; then
    : "${NETCATTY_TEST_BINARY:?Set the GPUI test binary path for Monitor checks}"
    monitor_compare=(node "$patches/monitor/compare-loopback.mjs" "${sdk%/packages/plugin-sdk}" "$work" "$NETCATTY_TEST_BINARY")
    "${monitor_compare[@]}"
    if [[ "${NETCATTY_REPAIRED_CHECKS:-0}" == 1 && -z "${NETCATTY_MONITOR_PROCESS_REUSE:-}" ]]; then
        NETCATTY_MONITOR_PROCESS_REUSE=repaired "${monitor_compare[@]}"
        NETCATTY_MONITOR_PROCESS_REUSE=paused "${monitor_compare[@]}"
    fi
fi
if [[ "${NETCATTY_MONITOR_PLATFORM_LOGS:-0}" == 1 ]]; then
    : "${NETCATTY_TEST_BINARY:?Set the GPUI test binary path for platform log checks}"
    node "$patches/monitor/platform-logs.mjs" "${sdk%/packages/plugin-sdk}" "$work" "$NETCATTY_TEST_BINARY"
fi
if [[ "${NETCATTY_MONITOR_DARWIN_LOGS:-}" == darwin ]]; then
    : "${NETCATTY_TEST_BINARY:?Set the GPUI test binary path for macOS log checks}"
    node "$patches/monitor/live-macos.mjs" "${sdk%/packages/plugin-sdk}" "$work" "$NETCATTY_TEST_BINARY"
fi
if [[ "${NETCATTY_UPGRADE_CHECKS:-0}" == 1 || "${NETCATTY_INFLUX_TRANSITION:-0}" == 1 || "${NETCATTY_POSTGRES_TRANSITION:-0}" == 1 ]]; then
    : "${NETCATTY_TEST_BINARY:?Set the GPUI test binary path for upgrade checks}"
    : "${NETCATTY_ORIGINAL_PACKAGES:?Set the pinned original Monitor and Database package directory}"
    python3 -B "$patches/upgrade.py" "$work" "$probe"
    if [[ "${NETCATTY_POSTGRES_TRANSITION:-0}" == 1 ]]; then
        NETCATTY_SOURCE_PACKAGES="$work/upgrade/original" NETCATTY_UPGRADE_PACKAGES="$work/upgrade" \
            node "$patches/db/postgres-password.mjs" original
    fi
    if [[ "${NETCATTY_INFLUX_TRANSITION:-0}" == 1 ]]; then
        NETCATTY_SOURCE_PACKAGES="$work/upgrade/original" NETCATTY_UPGRADE_PACKAGES="$work/upgrade" \
            node "$patches/db/influx3-series.mjs" original
    fi
fi
mkdir -p target/plugin-baseline
out=$(mktemp -d "$PWD/target/plugin-baseline/repaired.XXXXXXXX")
cp "$work/database.ncpkg" "$work/monitor.ncpkg" "$out/"
# Keep the exact packages exercised by the Settings window. Rebuilding even
# identical sources can change chunk names and trigger a same-version conflict.
if [[ -d "$work/upgrade" ]]; then
    mkdir -p "$out/upgrade/original" "$out/upgrade/next"
    for stage in original next; do
        for name in database monitor; do
            src="$work/upgrade/$stage/$name.ncpkg"
            dst="$out/upgrade/$stage/$name.ncpkg"
            cp "$src" "$dst"
            cmp "$src" "$dst"
        done
    done
    cp "$patches/LOCAL-UPGRADE.md" "$out/upgrade/README.md"
    echo "Local upgrade and rollback fixtures in $out/upgrade"
fi
echo "Repaired packages for fresh isolated profiles only"
echo "$out"
