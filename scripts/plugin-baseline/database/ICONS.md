# Database 0.3.6 button checks

Run from the GPUI checkout. Use the V1 source at `cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad`, a source package directory from that revision and matching snapshots from `db/connection-reference.mjs`. The first test opens only the welcome page, engine picker and Neo4j form. The second runs exclusively on a new in-memory SQLite sample. Neither test needs local connections, external servers or an existing profile.

```bash
set -eu
base="$PWD/target/plugin-baseline"
out="$(mktemp -d "$base/icons.XXXXXX")"
ref="$base/connection-reference.JxjAcF"
export NETCATTY_SOURCE_PACKAGES="$base/pack306"
export NETCATTY_VITE_NODE=/usr/local/bin/node
scripts=scripts/plugin-baseline/database
node "$scripts/icons-reference.mjs" target/v1-design/database "$ref" "$out/electron"
python3 -B scripts/dev-macos.py test --offline --print-test-binary >"$out/build.stdout"
cp "$(tail -1 "$out/build.stdout")" "$out/test"
export NETCATTY_DB_ICONS=1 NETCATTY_BASELINE_PLUGIN=database
export NETCATTY_BASELINE_EPOCH_MS=1797681600000 TZ=UTC SEED=0
capture_icons() {
  export NETCATTY_BASELINE_OUT="$1/native" NETCATTY_DB_DANGER_ICON="$2"
  mkdir -p "$1/native"
  for locale in en zh-CN; do
    for width in 760 1100; do
      for theme in light dark; do
        NETCATTY_BASELINE_LOCALE="$locale" NETCATTY_BASELINE_WIDTH="$width" NETCATTY_BASELINE_THEME="$theme" \
          "$out/test" --ignored --nocapture --test-threads=1 native_plugin_viewport \
          >"$1/native/$locale-$width-$theme.log" 2>&1
      done
    done
  done
}
capture_icons "$out" 0
../netcatty/node_modules/.bin/electron "$scripts/icons-check.cjs" "$out"
echo "$out/check.json"

danger="$out/danger"
mkdir -p "$danger"
NETCATTY_BASELINE_OUT="$danger" node "$scripts/icons-danger-reference.mjs" target/v1-design/database
capture_icons "$danger" 1
../netcatty/node_modules/.bin/electron "$scripts/icons-danger-check.cjs" "$danger"/icons-danger-reference.* "$danger"
echo "$danger/danger-check.json"
```

In `icons317`, all 16 button cases passed. The hidden Electron window rendered the original fixture and emitted a single click from each image. GPUI exercised the live plugin under the test host. It opened the picker from the New glyph and returned from the Neo4j form through the Back glyph. A second pass started in Name and moved back through Parse, URI, Edit, Close and Back before pressing Enter. The form's weak input handles expired in all eight runs. This checks those controls only. Overall process memory is measured separately.

The 64 resting and hovered images are checked for a visible cross in the appropriate theme color, a left-pointing chevron and hover feedback. Both images are flex items, so the middle alignment declaration at line 96 cannot establish normal inline behavior. Lines 147, 149, 152 and 224 were observed in the Electron renderer. The hover check measures the visible background change. It does not require exact whole-button filter equivalence.

## SQLite drafts across processes

Run `bash scripts/test-plugin-react-source.sh` after building the local GPUI SDK. The script requires both passes of
`source_live::cold_drafts::original_sqlite_cold_drafts` using the same
private profile. Each phase starts a separate GPUI test executable.

* Save installs Database 0.3.6, launches the SQLite sample and edits three
  query tabs. It creates a second empty in-memory connection through New,
  edits a fourth tab and checks both sets of persisted SQL by connection ID.
* Restore opens the installed plugin without reinstalling or re-enabling it.
  Connect in reverse order. Run the memory query, which returns its marker
  only when the customers table is absent. Switch through all three sample
  queries, which require customers or orders, and check each result. Switch
  back to the memory tab and check its editor and retained result.

The test waits for autosave before leaving each connection. It does not
exercise forced quit during debounce. The stock package restores at most
three SQL tabs per connection (`sqlDrafts.slice(0, 3)` in DatabaseWorkbench).

## Danger confirmation and cancellation

Line 156 is exercised through the destructive SQL warning in AuxDrawers. Each fresh sample creates the single empty table `netcatty_icons_probe`. The test opens its DROP warning, cancels, reopens and clicks the play image inside Execute Anyway. It reads the SQLite schema after creation, cancellation and confirmation. Each query produces a distinct result that does not appear literally in its source. The expected counts are 1, 1 and 0. Both dialogs must dismiss and return to an editable query.

The Electron reference runs real V1 workbench code and sql.js in the original regression harness. A separate isolated Electron window renders the captured trees. Its mouse clicks must target the same node IDs as the SQL replay, including the image. GPUI runs V1 and sql.js in the test host and sends native pointer events to Cancel and the play image. Both paths check that the active icon points right and is visible in white over a red background. These are eight cases per renderer across both themes, widths and languages.

The original connection toast floats over the button for four seconds. The earlier `icons321/icons-danger-reference.OHHQ2q` fixture captured it. The image test correctly rejected that frame even though clicks passed through to the button. The final reference in `icons321/icons-danger-reference.20Z96s` lets the notice expire normally. No layer is removed by the test.

Static inspection found seven button sites with a danger class and an Icon child in AuxDrawers (two), GlobalSearchDrawer, RedisWorkbenchTab, ServerMonitorTab, SqlQueryTab and UserAdminTab. The Commit button in SqlQueryTab has no icon. Conditional sites may render another class or be disabled. This run exercised the disposable sample table confirmation. A separate scenario below exercises the other AuxDrawers button.

## Transaction and table previews

Use the same V1 revision and the test binary built above. The package folder must contain the unmodified V1 Database source build. From the GPUI directory the recorded run can be repeated with the following command.

```bash
base="$PWD/target/plugin-baseline"
NETCATTY_VITE_NODE=/usr/local/bin/node bash scripts/plugin-baseline/database/icons-table-check.sh \
  "$base/icons333/test333" "$base/wheel326/new"
```

Only the in-memory SQLite sample is used. A new empty table named `netcatty_icons_probe` must be created successfully before the checks. The four native runs use a 1100 × 760 viewport with English and Chinese, light and dark. Electron renders real V1 frames at both 760 and 1100 pixels wide in an isolated window. Neither run interacts with the desktop or a saved database.

| Operation | Query result before | Query result after |
| --- | --- | --- |
| Begin, insert two rows, Rollback | 2 rows in transaction | 0 rows |
| Begin, insert two rows, Commit | 2 rows in transaction | 2 rows |
| Truncate Table ▸ Close | 2 rows | 2 rows |
| Truncate Table ▸ check icon | 2 rows | 0 rows |
| Drop Object ▸ Close | 1 table | 1 table |
| Drop Object ▸ check icon | 1 table | 0 tables |

The native run selects transaction mode with a fixture event, then uses mouse input on the transaction buttons, table context menu, preview Close button and check image. It waits for each old preview tree to be released. On Electron the original workbench harness runs the same operations. The real renderer must emit the recorded Close or check-image click exactly once. Temporary success notifications may float over a button during fast replay. This test checks hit targets, hover state and SQL results. It does not evaluate pixels under those notices.

The other five icon sites remain outside this SQLite workflow. SqlQueryTab cancellation is explicitly unsupported by synchronous sql.js. GlobalSearchDrawer Stop requires a search that stays active long enough for user input. RedisWorkbenchTab Stop MONITOR requires a Redis session. ServerMonitorTab and UserAdminTab need suitable disposable server sessions or accounts. No session termination or account deletion is attempted. The transaction Rollback and Commit buttons have no icon and are covered as adjacent controls.

## Redis Stop MONITOR

Run from the GPUI checkout with local Docker and the Database 0.3.6 source package. Use a newly built test binary. The script rejects the older Redis test that exercised only keys and Pub/Sub.

```bash
set -eu
base="$PWD/target/plugin-baseline"
out="$(mktemp -d "$base/redis-check.XXXXXX")"
python3 -B scripts/dev-macos.py test --offline --print-test-binary >"$out/build.stdout"
cp "$(tail -1 "$out/build.stdout")" "$out/test"
export NETCATTY_SOURCE_PACKAGES="$base/live335" NETCATTY_TEST_BINARY="$out/test"
node scripts/plugin-baseline/db/native.mjs redis
# Optional additional run on macOS
NETCATTY_NATIVE_LEAKS=1 node scripts/plugin-baseline/db/native.mjs redis
```

The test starts a new pinned Redis 7.4 container on a random loopback port. It installs V1 into an empty GPUI test profile and opens a 1440 × 1100 test window. No external Redis endpoint is accepted by the script.

The original Redis workbench starts MONITOR three times. The pointer clicks the square area of Stop MONITOR twice. The console runs CLIENT LIST from the Keys tab to check the actual server listener count at each step. The expected sequence is 0 → 1 → 0 → 1 → 0 → 1. The host must also retain exactly one ordinary stream plus each active listener.

Each active interval writes a different marker, reads it back and deletes the test key. Its SET command must appear once on the monitor tab. During each stopped interval the console writes and reads a separate marker. After restart the next live SET must arrive without the stopped marker appearing. Closing the CLI and clearing its history keeps the log check independent of console output.

The final monitor and Pub/Sub subscription remain active when the plugin is disabled. The host must release all three streams, the mounted page, the view tree and the shell. The fixture removes the container on exit. This check covers GPUI interaction and live Redis results. It does not check Electron pixels, non-default Redis authentication or long-run memory growth.

Recorded under `target/plugin-baseline/redis343` with `test343`, `live335` and Redis 7.4.12. The prior `test341` passed the original lane and was correctly rejected by the new check (`baseline.log`, `negative.log`). The ordinary run, macOS exit check and verbose rerun passed (`run.log`, `leaks.log`, `trace.log`). The verbose run completed six server counts and three live event checks in 20.72 seconds. The exit check reported zero leaked bytes with restricted process inspection. The stream and reference assertions ran independently of this tool.

## Redis lifecycle in one window

For the long test use the same package and binary setup as above. Keep both environment variables exported. Each run creates its own loopback fixture and a fresh GPUI profile.

```bash
node scripts/plugin-baseline/db/redis-cycles.mjs >"$out/cycles.json" 2>"$out/cycles.log"
```

The test keeps the same Redis tab, server and application process alive throughout 100 rounds. A separate observer uses CLIENT LIST to count listeners. Redis omits this command from MONITOR, so a unique ECHO command per round must also appear in the live log. After clicking Stop the observer must find no monitor clients, only the observer and the ordinary workbench connection. The GPUI host must have exactly one remaining Redis stream. The test clicks Clear after each stop to remove intentionally retained log data, lets pending input timers run and checks that the active view tree was released.

The script records the process resident size at each tenth stop, plus active allocation counts, live bytes and allocator reservations on macOS. After 100 stops the observer disconnects. The same tab runs the write, readback, restart and simultaneous unload checks described above. An older executable that skips the loop fails the cycle count.

Use 300 rounds to check that usage stabilizes after filling the bounded permission history. Verify its 100-entry limit separately.

```bash
NETCATTY_REDIS_CYCLES=300 node scripts/plugin-baseline/db/redis-cycles.mjs >"$out/long.json" 2>"$out/long.log"
CARGO_PROFILE_TEST_DEBUG=0 cargo test --offline --locked -p netcatty-domain --lib audit_log_caps_at_100_entries_and_round_trips_json
```

The recorded runs under `target/plugin-baseline/redis344` used `live335` and Redis 7.4.12. The 100-round run (`drained.log`, `drained.json`) completed in 57.44 seconds. The 300-round run (`long.log`, `long.json`) took 117.14 seconds. Both passed the final readback and unload checks.

| Round in 300-round run | Live allocations | Live bytes | Resident KiB |
|---|---:|---:|---:|
| 10 | 27,319 | 30,349,296 | 145,792 |
| 100 | 27,858 | 30,051,136 | 145,520 |
| 300 | 27,813 | 29,879,424 | 138,896 |

A separate 100-round diagnostic run enabled macOS allocation tracing only for the isolated executable. Snapshots at 10, 50 and 90 rounds identified 78, 358 and 638 allocations through `Policy::record_rpc_decision` (`stack.log`, `diff90.log`). This is seven additional allocations per start as the permission history fills. Two snapshots reported an unresolved stack identifier, so these are attributable counts only. The history evicts the oldest entries above 100, verified in `audit.log`. The ordinary 300-round run reserved 80 MiB throughout. Every sample from round 210 through 300 had the same resident size. No continuing increase appeared in this workload. The traces use a separate run because recording allocation stacks adds overhead.

## Remote SQL Cancel

The SQL toolbar displays a square Cancel button during execution. Run in the GPUI checkout with local Docker and the original Database 0.3.6 package. Each run uses an empty application profile and a disposable database on a random loopback port.

```bash
set -eu
base="$PWD/target/plugin-baseline"
out="$(mktemp -d "$base/cancel-check.XXXXXX")"
python3 -B scripts/dev-macos.py test --offline --print-test-binary >"$out/build.stdout"
cp "$(tail -1 "$out/build.stdout")" "$out/test"
export NETCATTY_SOURCE_PACKAGES="$base/live343" NETCATTY_TEST_BINARY="$out/test"
NETCATTY_LIVE_CANCEL=1 node scripts/plugin-baseline/db/native.mjs postgres mysql mariadb
# Additional independent PostgreSQL observer using the original driver
observer="$PWD/scripts/plugin-baseline/db/postgres-cancel.mjs"
(cd target/v1-design/database && node --import tsx "$observer")
# Optional exit check on macOS
NETCATTY_NATIVE_LEAKS=1 NETCATTY_LIVE_CANCEL=1 node scripts/plugin-baseline/db/native.mjs postgres
```

The GPUI test records the original server session ID, starts a 30-second statement and clicks the square area of Cancel. Within ten seconds it must receive the server's explicit interruption error, leave the running state, hide Cancel and return to the original stream count. A new query must return the original session ID alongside 713. PostgreSQL consumes a temporary sequence value as part of the sleep argument. Its session-local current value survives the canceled statement, so the readback also proves that the server evaluated that argument. The MySQL family uses a conditional sleep and a fresh arithmetic result. The ordinary create, read, update, delete and grid tests then run on the same workbench, followed by plugin teardown.

The additional PostgreSQL test opens a second connection and checks server activity every 20 ms. It must see the same backend before execution, actively waiting on PgSleep, reading the recovery query and operating on the sample table. After GPUI exits only the observer may remain. The test fails if any phase is missing.

Recorded in `target/plugin-baseline/cancel349` using its own `test349` and `live343`. The prior executable was rejected for missing cancellation coverage (`negative.log`). Times include UI processing up to the visible server error and are single-run observations.

| Server | Error | Click to acknowledgment | Evidence |
|---|---|---:|---|
| PostgreSQL | 57014, user cancellation | 196 ms | pg.log |
| MySQL | 1317, interrupted | 200 ms | mysql.log |
| MariaDB | 1317, interrupted | 193 ms | mariadb.log |

The independent observer first saw PostgreSQL 17.12 backend 91 throughout all four phases, then zero remaining workbench clients (`witness.log`). The separate macOS run reported zero leaked bytes with restricted process inspection (`pg-leaks.log`). The isolated workbench checks do not exercise an external network, TLS or SQLite cancellation.

An earlier observer watched only CREATE TABLE and missed that short statement before the next schema refresh (`verify.log`). The final observer accepts any of the explicit sample-table operations for this phase and requires every observed operation to stay on the same backend. Three fresh PostgreSQL containers passed in sequence, including the active PgSleep and final zero-client checks (`observer-1.log`, `observer-2.log`, `observer-3.log`).

## PostgreSQL search and administration

Use a fresh directory containing the original V1 database.ncpkg built with
the React source builder and --release. The test binary must include
shell::plugin_settings_tests::source_live::original_workbench.
On macOS arm64 with the host runtime dependencies already built, run

```bash
set -eu
export NETCATTY_SOURCE_PACKAGES="$(mktemp -d)"
fixture="$NETCATTY_SOURCE_PACKAGES"
mkdir "$fixture/database"
git -C ../netcatty-database-plugin archive cfa6dcf | tar -xf - -C "$fixture/database"
(cd "$fixture/database" && npm ci --ignore-scripts --no-audit --no-fund)
node "$PWD/packages/plugin-sdk/experiments/react-source/build.mjs" \
  "$fixture/database" "$fixture/database.ncpkg" --release
(cd "$fixture" && npm install --ignore-scripts --no-audit --no-fund pg@8 @embedded-postgres/darwin-arm64@17.12.0-beta.19)
export NETCATTY_PG_BIN="$fixture/node_modules/@embedded-postgres/darwin-arm64/native/bin"
export NETCATTY_TEST_BINARY="$(python3 -B scripts/dev-macos.py test --offline --print-test-binary)"
node scripts/plugin-baseline/db/postgres-search-cancel.mjs
```

For the repaired package, use the same disposable fixture and replace only
its database.ncpkg with the output from build-repaired.sh. Build with the
current React SDK including table-atomic.mjs and table-flow.mjs. Run
`NETCATTY_PG_DISCONNECT=1 node scripts/plugin-baseline/db/postgres-search-cancel.mjs`.
The additional checks try closing a dirty table, cancel disconnect, attempt
deletion and then commit the retained insert. They repeat disconnect and
deletion with the table closed and a manual transaction still open. The
observer checks the original backend and both committed rows. The same
flag works with the shared Monitor fixture below.

Run from the GPUI root after npm ci and npm run build:plugin-runtime-deps.
For direct PostgreSQL, click Test Connection with Allow once, then Save
& Connect with Allow for this session. Before disabling the plugin, require
exactly two local network prompts and one network.stream session grant for
the fixture TCP endpoint. SSH runs retain their separate tunnel review.
After disabling Database, verify that its grant list is empty. Re-enable
the plugin, reopen the saved direct connection and require one fresh
confirmation. Allow once must leave the grant list empty.

After running the restored draft once, start a tagged 90-second sleep on
the same direct connection. Wait for the independent observer to see that
backend running the query and for the new SQL to autosave. Exercise the host
actions used by Revoke all while Database remains enabled. The test cluster
sets client_connection_check_interval to 100 ms so PostgreSQL can notice a
disconnected client during a long statement. Require the backend to disappear
within eight seconds, the stream count to reach zero and the old view to drop.
Reopen the saved connection, approve the endpoint for this session, check the
restored editor and run a fresh marker query. Verify a different idle backend
and exactly one session grant for the fixture endpoint. Revoke again and check
both the server and grant list are empty. This exercises the settings handler's
host calls directly. It does not click through the Settings window.

The script creates and stops its own loopback cluster and deletes the
temporary profile. The package directory remains available for repeats.
It checks a blocked global search, recovery and sample table edits, then
cancels a tagged sleep and dismisses and confirms removal of a disposable
NOLOGIN role. The grid also submits two rows with key 41. Before retry, the observer
checks the server error, an empty table and the original idle backend with no
open transaction. Change only the second key to 42 in the retained drafts.
Both titles must survive independent readback and reopening the table.

The SQL toolbar then switches to Manual Tx. Start each transaction with
Begin and insert two rows in the table grid. The first pair reuses key 43.
The observer checks the failed second insert on the original backend and
its aborted transaction. Discard the grid drafts and use SQL Rollback.
For the next two pairs use keys 43 and 44. After each grid Commit, the
workbench displays both new rows and the original plugin reports
“Committed 2 changes”. The observer must still see only keys 41 and 42.
Use SQL Rollback for the first valid pair and SQL Commit for the next.
Check the exact transaction command on the backend and independently
read the two or four expected rows. Return to Auto Tx and reopen the table.
In the shared Monitor run, require another sample on the database SSH
connection during each of the three open transactions.

Keep the account writable and switch the workbench to Read-Only. Try
separate INSERT statements with Run and Analyze. Each must show a fresh
warning and allow a subsequent SELECT. The observer checks that even a
rolled-back INSERT would have been detected by the unused sequence and
that only keys 41 through 44 remain. Reopen the grid and check its read-only
footer and absence of write controls. In Server Monitor try disabled Cancel
and Kill, then unlock and check the original tagged query is still running.
When the first Kill preview opens, turn Read-Only back on, try the disabled
Confirm and dismiss the preview. Verify the transaction is still active
before unlocking for the second attempt. This exercises the plugin's UI
guard on PostgreSQL. Database privileges must be tested separately.

After editing the SQL tab, wait for the original plugin to persist the
multiline draft under the saved connection ID. Disable it, release the view
and streams, enable it again and reconnect through Edit. Check the exact
editor text, including Chinese and emoji. An independent observer checks
that the backend changed and a dedicated sequence is still unused. Only
then click Run and require exactly one sequence increment at teardown.
The process list also distinguishes cancelling a query from terminating a
session. After cancellation the same fixture backend starts a transaction,
inserts key 45 and sleeps under a fresh tag. Filter to that single process,
click Kill and check the exact SQL and PID. Dismiss the first preview and
verify the tagged statement still runs with a transaction ID. Confirm the
second preview. The fixture must disconnect with SQLSTATE 57P01, disappear
from both the process list and pg_stat_activity, and leave keys 41–44 only.
The workbench backend must stay connected. Rebuild the source packages with
the updated React SDK before running this test. Older bundles can clip the
last action in a row of nonwrapping buttons.

## PostgreSQL through a selected SSH host

Use the same disposable setup and exports as the preceding section. The
GPUI workspace supplies ssh2. The optional run also needs
ssh-keygen on PATH.

```bash
NETCATTY_PG_TUNNEL=1 node scripts/plugin-baseline/db/postgres-search-cancel.mjs
```

The SSH fixture accepts a single generated test identity on loopback and
forwards only to the PostgreSQL port created by this invocation. Host keys
are pinned in the temporary vault. It does not provide shell access.
The original connection drawer selects the fixture in the host picker.
Cancel the first test, approve the second without remembering, then approve
the third with persistence. Check the durable badge before saving. The
server must observe exactly six forwarded streams across the two approved
tests, saved connection, cancellation, draft restoration and a binding test
after restarting the plugin worker. The last test uses the saved tunnel and password without reselection.
Check the temporary profile for a single connection and no plaintext password
in either storage.json or host-bindings.json. The plugin's own saved token
must match the SHA-256 key in the host binding table. Verify that the host
table contains no raw bearer token. Revoke from Edit and dismiss
without saving. Restart the worker again and check that the stale badge
cannot authorize another stream. Verify traffic in both directions,
PostgreSQL results and zero remaining forwarding sockets. This uses a
temporary in-memory secret store shared across workers in the same process.
The desktop client is a GPUI test window. This does not exercise a physical
SSH appliance or an interactive system credential prompt.

## Monitor and Database in one GPUI window

Use the PostgreSQL setup above. Add the pinned Monitor package to the same
temporary package directory. Keep its source beside the package so the
SSH fixture can match the original collector strings exactly.

```bash
mkdir "$fixture/monitor"
git -C ../netcatty-monitor-plugin archive d2fa46f | tar -xf - -C "$fixture/monitor"
(cd "$fixture/monitor" && npm ci --ignore-scripts --no-audit --no-fund)
node "$PWD/packages/plugin-sdk/experiments/react-source/build.mjs" \
  "$fixture/monitor" "$fixture/monitor.ncpkg" --release
NETCATTY_PG_TUNNEL=1 NETCATTY_PG_MONITOR=1 node scripts/plugin-baseline/db/postgres-search-cancel.mjs
```

Both installed workbenches use the same temporary profile. The test clicks
their sidebar entries and opens the native terminal through the Monitor
connection review. The first three Monitor polls must share the live
PostgreSQL SSH client. The host opens a separate interactive login.
Both authenticated clients then qualify for the pool's channel reuse.
The server counts polls on each path. Only those two connections are
permitted by the final assertions.
The server returns synthetic metrics and two fixed terminal replies. It
never executes a command or launches an operating system shell.

A held collector must close on removal while the PostgreSQL channel is
still open. The observer's original backend PID must appear in three SQL
results during polling, after removal and after reauthorizing Monitor.
Both terminal replies must appear on the same native session, one before
removal and one after disabling Monitor. After each of four Database
shutdowns the Monitor card must report two fresh polls. This includes the
draft restoration and two further restarts for revocation and stale tunnel rejection.
After the last disable, the test requires zero pending dials, live uses
and leases. It then shortens the idle timeout to 250 ms in the isolated
process. Both SSH clients must disconnect at the server and the pool must
empty before the GPUI window closes.

### Revoking a live tunnel from another process

Use the same disposable PostgreSQL cluster, SSH server and two original packages.

```sh
NETCATTY_PG_TUNNEL=1 NETCATTY_PG_MONITOR=1 NETCATTY_PG_EXTERNAL_REVOKE=1 \
  node scripts/plugin-baseline/db/postgres-search-cancel.mjs
```

After the restored draft runs, the Node observer checks the backend PID and the
single remaining SSH stream. It replaces only the temporary Database binding
file with an empty grant list. PostgreSQL and SSH must both show a disconnect
within eight seconds while GPUI still has the page mounted. The stale binding
must fail on restart without opening a sixth stream. The Monitor card must
continue sampling after each Database shutdown.

## Native SQLite window and restart

On macOS, run `bash scripts/plugin-baseline/monitor/native-picker.sh database`
from the GPUI checkout. Both original plugins use the same native window
harness. Use the local SDK workspace
when needed. The script builds the pinned Database package and launches
two hidden AppKit processes with a shared temporary profile.

The first selects SQL inside otherwise invalid text, clicks Run Selection,
updates a sample row with RETURNING, reads it again and checks the saved
draft. The second opens the stored connection without reinstalling the
plugin. It must restore the exact multiline draft, then read the original
seed row from the newly created in-memory demo database. This exercise
does not open a user's SQLite file.

For the active-window keyboard path, use the test program and package
directory from the original V1 source build and run

```sh
"$NETCATTY_TEST_BINARY" --ignored --exact --nocapture \
  shell::plugin_settings_tests::source_sample::original_sqlite_demo_launch
```

Check for both selected-SQL results. Inactive windows intentionally ignore
these shortcuts.
