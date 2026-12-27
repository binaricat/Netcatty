# Database engine picker

The disconnected V1 Database 0.3.6 chooser has 76 entries on four pages
(24, 24, 24, 4). This check covers both light and dark themes, English and
Simplified Chinese, and 1100×760 and 760×760 viewports at 2x. It opens no
connection and uses no saved account. It requires the original test checkout
with dependencies under `target/v1-design/database`, an adjacent Electron
checkout with dependencies (or `NETCATTY_HOST_ROOT`), its GPUI source package
and a macOS GPUI test executable containing the picker capture.

Run these commands from the GPUI repository. Use the executable and source
package from the current build. The example identifiers below are the first
build to pass this check.

```sh
node --test scripts/plugin-baseline/database/picker-compare.test.cjs
node scripts/plugin-baseline/database/picker-reference.mjs
export NETCATTY_SOURCE_PACKAGES="$PWD/target/plugin-baseline/events111"
scripts/plugin-baseline/database/picker-capture.sh target/plugin-baseline/test107 target/plugin-baseline
```

The reference script prints a new `picker-reference.*` directory. The capture
script prints a new `picker-native.*` directory. Supply those two directories to
the comparison program. Reuse the reference only while the Electron rendering
harness, themes, fonts, original plugin and resources remain unchanged.

```sh
node scripts/plugin-baseline/database/picker-compare.cjs \
  target/plugin-baseline/picker-reference.adSJoY \
  target/plugin-baseline/picker-native.2YWZwk
```

## Reading the result

- The reference replays the stock workbench through its own test harness,
  then measures the real Electron renderer. The native capture activates
  the same buttons by ID, scrolls with real wheel events, and saves top
  and bottom frames for each page. It exercises pagination and layout.
  Pointer hit testing of every individual card is outside this check.
- The comparator checks the ordered labels and original image asset paths.
  It compares every fully visible card, including both shots where they
  overlap. It fails if even one card never appears in full or any combination
  has fewer than 76 distinct labels. A larger collection or viewport change
  could require intermediate scroll stops. Clipped fragments do not count.
- The PNG comparison uses actual image pixels, with the Electron image box
  as a starting point. It aligns icon rasters locally and measures the shift
  separately so a missing icon cannot pass by hiding in a full-window mean.
  Card edges and vertical shifts tolerate up to 2 logical pixels, horizontal
  icon shifts up to 1. For a 26×26 icon, the sum of RGB differences may not
  exceed 16% of the reference contrast against the tile. The non-background
  area must retain 65–140% of the original icon coverage and 55–165% of the
  label coverage. The number of painted text lines must match. These are
  visual regression limits for this fixture, not assertions of pixel identity.
- A visual mismatch exits nonzero and writes `picker-comparison.json` and
  paired crops of the first failing row of each frame in the native folder.
  For example `differences/en/light-1100-4-top-electron.png` and
  `differences/en/light-1100-4-top-gpui.png`. The JSON includes every failure,
  not just the previewed row. Structural failures such as a missing asset stop
  immediately. Keep a separate native directory per run.
- The initial captures reproduced the first picker screen from `mono89` and
  `home101` byte for byte in all eight configurations. Build 102 exposed one
  extra line on page four at 1100px. The Apache Cassandra / ScyllaDB label
  occupied three lines versus two in Electron. All four cards grew by 13px.
  This is a known negative comparison for validating the script.
  The failing capture is `picker-native.Ekvek7` in the original test directory.
- Build 107 passed all 952 full-card observations across 608 distinct
  engine/configuration pairs. Card edges and icon positions varied from
  the originals by at most 1.5 logical pixels. Some icon edges rasterized
  differently. Under the original 40% limit the worst icon difference was
  39.64%. With area filtering for small rasters, build 111 reached 12.67%.
  The updated 16% limit rejects the old thin-line loss. The native capture
  prints the number and decoded byte size of resident images at each page.
  This excludes GPU allocation, transient decoding and the rest of the app.

### Local model with the original BI workbench

This opt-in check uses the disposable SQLite sample only. The prompt specifies
the fields and aggregation. It does not include a full query or the counts.
The test selects each Catty permission mode, returns to Confirm and verifies
that the plugin's declared read runs without a write prompt. It checks the
recorded SQL and its arguments and limits against the disposable sample. It checks
the model answer, refuses the chart once, allows it, pins it, reopens the SQL,
reads the saved chart definition from the temporary profile and checks teardown.
The same run tests a deterministic model fixture that inspects the actual requests.

Use Node 24.24, Ollama 0.32.4, a GPUI test binary built with UI test support
and an unused loopback port. The initial public model download is about 1.4 GB.
The temporary profile must be separate from installed models. Only the Ollama
subshell uses a temporary home, so the packer can use its usual offline npm cache.

```bash
export NETCATTY_TEST_LOCAL_QWEN_PORT=41879
mkdir -p target/plugin-baseline
(
  set -eu
  export HOME="$(mktemp -d "$PWD/target/plugin-baseline/qwen.XXXXXXXX")"
  echo "$HOME"
  export OLLAMA_HOST="127.0.0.1:$NETCATTY_TEST_LOCAL_QWEN_PORT"
  export OLLAMA_MODELS="$HOME/models" OLLAMA_NO_CLOUD=1
  export OLLAMA_CONTEXT_LENGTH=8192 OLLAMA_NUM_PARALLEL=1
  unset OLLAMA_API_KEY
  if nc -z 127.0.0.1 "$NETCATTY_TEST_LOCAL_QWEN_PORT"; then
    echo "Choose an unused test port" >&2
    exit 1
  fi
  ollama serve >"$HOME/service.log" 2>&1 &
  pid=$!
  trap 'kill "$pid" 2>/dev/null || true' EXIT
  until curl -fsS "http://$OLLAMA_HOST/api/tags" >/dev/null 2>&1; do
    kill -0 "$pid"
    sleep 1
  done
  kill -0 "$pid"
  ollama pull qwen3:1.7b
  python3 -B scripts/plugin-baseline/database/prepare-local-bi.py
  wait "$pid"
)
```

In another shell from this checkout, run the following after preparation.
Stop the temporary server when finished and discard only the printed test home.

```bash
NETCATTY_TEST_LOCAL_QWEN_PORT=41879 bash scripts/plugin-baseline/database/local-bi.sh "$NETCATTY_TEST_BINARY"
```

The local profile fixes the seed and temperature and selects the non-thinking
branch of the installed template. No stored response or tool invocation is
inserted. The observed model digest was
`c320561d9c7fd2e4009f186dbacfa66e701c7b03e3ce0833e0e51ebe784dd44a`.
Different generations can fail the intentionally narrow query and answer checks.
This does not qualify a cloud provider, arbitrary prompts or other engines.

### Reopen an AI dashboard after a process exit

From the GPUI checkout, use a current UI test binary and a directory
containing the V1 Database package produced by `package.sh`.

```bash
bash scripts/plugin-baseline/database/bi-restart.sh "$TEST_BINARY" "$SOURCE_PACKAGES"
```

Each of the eight runs starts a separate process to build the dashboard
through the assistant. The default model is a deterministic fixture.
The original SQLite demo, user approval clicks and plugin storage are real.
The process exits before a fresh host reads the same temporary installation.
The second host must discover the enabled plugin without reinstalling it.
Change the demo via its query editor, then open Tools and BI Dashboard.
The enterprise count must change from 2 to 4 while pro stays at 1.
Check the saved card identity, chart drawing, grid values and absence of a
stored result. Scroll the chart, click the pro slice, check the filtered
grid and clear the filter. Click Remove, check the empty dashboard and read the saved
cards again. The whole temporary installation is removed on return.

For a single replay with the isolated local Qwen instance prepared above,
set the same `NETCATTY_TEST_LOCAL_QWEN_PORT` and run the following.

```bash
out=$(mktemp -d "$PWD/target/plugin-baseline/bi-local-restart.XXXXXXXX")
NETCATTY_SOURCE_PACKAGES="$SOURCE_PACKAGES" NETCATTY_BASELINE_PLUGIN=database \
NETCATTY_BI_RESTART=1 NETCATTY_BI_SEED_MODEL=qwen SEED=0 \
NETCATTY_BASELINE_WIDTH=1100 NETCATTY_BASELINE_THEME=dark NETCATTY_BASELINE_LOCALE=en \
NETCATTY_BASELINE_OUT="$out" "$TEST_BINARY" --ignored --nocapture --test-threads=1 \
--exact runtime::plugin_host_views::capture_tests::native_plugin_viewport
```

This checks plugin startup in separate GPUI test processes. It does not
launch the packaged application or use a user profile.

### Time the 10,000-row SQLite setup separately

Use a GPUI test binary and a fresh V1 preview package from package.sh.
The test opens an isolated in-memory sample with three initial rows.
Both runs verify the same page count, 500-row page, scrolling, editing,
undo, and view release. The default still inserts all 9,997 rows in one
statement. The diagnostic run splits only the test setup, reporting
confirmation separately for 1,000, 2,000, 3,000 and 3,997 rows. It does
not change the runtime deadline or rewrite a user's statements.

```sh
export NETCATTY_SOURCE_PACKAGES="$SOURCE_PACKAGES" NETCATTY_PLUGIN_TIMINGS=1
for mode in 0 1; do
  NETCATTY_ROWS_PROFILE_SEED="$mode" "$TEST_BINARY" --ignored --nocapture --test-threads=1 \
    --exact shell::plugin_settings_tests::source_rows::original_sqlite_large_table_scroll_edit_and_release
done
```

Compare the longest event between each pair of seed markers with the
elapsed time including confirmation. Run without a sampling debugger
first. A paused worker can hit the elapsed-time limit even if it used
very little CPU.

### Welcome and overlapping controls

Run from the GPUI root with an absolute path to a GPUI test binary and a
fresh directory containing the pinned Database source package. The two
reference commands each print a separate output directory. Set
`WELCOME_REFERENCE` to the welcome directory printed by the first and
`LAYERS_REFERENCE` to the directory printed by the second.

```sh
node scripts/plugin-baseline/database/welcome-reference.mjs
node scripts/plugin-baseline/db/layer-reference.mjs
bash scripts/plugin-baseline/database/layers-check.sh "$TEST_BINARY" "$SOURCE_PACKAGES" "$LAYERS_REFERENCE"
bash scripts/plugin-baseline/database/welcome-capture.sh "$TEST_BINARY" "$SOURCE_PACKAGES"
node scripts/plugin-baseline/database/welcome-compare.cjs "$WELCOME_REFERENCE" "$SOURCE_PACKAGES"
NETCATTY_SOURCE_PACKAGES="$SOURCE_PACKAGES" "$TEST_BINARY" --ignored --test-threads=1 \
  original_notice_allows_clicking_covered_control original_palette_blocks_drawer_scroll_and_press \
  original_palette_resize_over_draft_keeps_input_and_hit_targets
```

The welcome comparison checks the names and roles reported by Electron
and GPUI for both locales, widths and themes. The layer replay measures
wheel movement and click destinations on five captured states in each
Electron configuration. The GPUI layers check repeats the drawer, palette
and notice cases across all eight configurations. It tracks release of
the search field and clicks inside the measured overlap of the notice
and the plain Save button on a temporary Neo4j draft. The separate
workbench tests exercise keyboard focus in a disposable English window.
Resize the palette with a partial search, continue typing and click History
after enlarging. This checks actual visibility and input routing, since a
clipped result can still have a valid accessibility label and bounds.
The command palette blocks the underlying drawer,
while an overlapping save notice still allows a second save. Neither
flow connects to a server.

Run `bash scripts/plugin-baseline/database/rows-check.sh "$TEST_BINARY"`
to also cover six in-memory SQLite workflows. The designer check changes
the primary key, edits and removes a foreign key, adds another and verifies
the final schema through two independent reads in the query editor.

### Sorted rows and pending changes

Use NETCATTY_HOST_ROOT with the updated React source SDK. In the unmodified
plugin run, sorting customers must detach the old cell when a primary key
changes position. Replay a double click that targeted 林徽因 before sorting,
check that Grace Hopper stays closed, then open 林徽因 at the new position.
The separate staged insertion test records the original loss of pending
data using NETCATTY_STAGED_SORT_CONTROL=1. This is a defect control.

Run `NETCATTY_DATABASE_SORT_CHECKS=1 NETCATTY_TEST_BINARY="$TEST_BINARY" bash scripts/plugin-baseline/build-repaired.sh`
to require the pending insert to survive the sort attempt, then discard it
explicitly and verify sorting works again. This gate also commits changes
and reopens the customer table to check the saved data.

### Select menu navigation and resize

```sh
"$TEST_BINARY" controls::select_tests --test-threads=1
NETCATTY_SOURCE_PACKAGES="$SOURCE_PACKAGES" "$TEST_BINARY" --ignored --test-threads=1 \
  --nocapture original_protocol_menu_follows_resize_and_releases_focus
```

The first group uses a generic select to exercise disabled choices,
opening a long list at the current value, Home and End, and dismissal
after moving the trigger. The original Database test opens an unsaved
Neo4j draft. It checks the actual painted menu on both sides of the
trigger, presses the exposed part of the trigger again, and selects HTTP
with the keyboard. The original plugin must change the port to 7474.
The last resize hides the trigger completely. The menu must release
focus without closing the form. Escape then dismisses the draft.
This test does not attempt a network connection.

## Keyboard paging across disabled controls

Build the original picker recording with `picker-reference.mjs` as above.
From the GPUI checkout on macOS run

```sh
bash scripts/plugin-baseline/database/pager-check.sh "$TEST_BINARY" "$SOURCE_PACKAGES" "$PICKER_REFERENCE"
```

The Electron harness reuses the same mounted surface and buttons for all
four successive states from the pinned V1 regression. It starts on the last
tile of page one and sends trusted Tab, Enter and Shift+Tab events. It checks
the emitted click before supplying each recorded page. GPUI runs the actual
packaged plugin. It starts at the search field and traverses the ten category
buttons and twenty-four tiles. At the first and last pages a button becomes
disabled immediately after activation. A keystroke in the reverse direction
must reach the other button. A final Enter in GPUI confirms the destination
by opening page two again. Closing the picker must release the search field.
No connection is attempted. The script checks eight combinations of language,
theme and width, including the macOS process leak report at exit.

## Graph gestures, live language switch and table sort

Use the original V1 checkout and a test package built with the fixed baseline
clock (1797681600000). Run from the GPUI root, with a Node executable supported
by the sibling Electron checkout. The first command prints the reference
directory to use as WORKBENCH_REFERENCE in the second command.

```sh
node scripts/plugin-baseline/db/workbench-states.mjs
bash scripts/plugin-baseline/db/workbench-states.sh "$TEST_BINARY" "$SOURCE_PACKAGES" "$WORKBENCH_REFERENCE"
```

The two languages, widths and themes give eight combinations. The isolated
Electron harness captures nine checkpoints per combination. GPUI replays
three of those checkpoints per combination. Check report.json alongside
the screenshots, live.log and graph.log. The comparison verifies image hashes,
sort order and graph zoom (100% on open, then 121% after the wheel event).
The GPUI replay also pans all six nodes into view, checks the centered
caption for truncation, opens the node, verifies its three properties and
closes the inspector. The data comes from a six-node fixture and the in-memory SQLite
demo. This does not test a Neo4j server or a remote BI service.
