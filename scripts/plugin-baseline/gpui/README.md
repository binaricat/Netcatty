# Native viewport captures

For the 15-state simulated fleet replay, see [Monitor captures](../monitor/README.md).

On a Mac with Metal, use Node 24.19 or later, the sibling database and monitor repositories with the pinned commits, and a built Electron SDK and CLI (`npm run build:plugin-runtime-deps` in the Electron checkout). Run from the GPUI repository.

```sh
bash scripts/plugin-baseline/gpui/capture.sh
NETCATTY_BASELINE_OUT="$PWD/target/native-repeat" bash scripts/plugin-baseline/gpui/capture.sh
diff target/gpui-baseline/gpui.json target/native-repeat/gpui.json
```

Use `NETCATTY_HOST_ROOT` to locate the SDK checkout or `NETCATTY_TEST_BINARY` for an up-to-date GPUI test binary. Each run rebuilds the two V1 source packages from git archives in a temporary directory. Each plugin, width and theme gets a fresh process and temporary profile. The outputs are 16 PNGs and `gpui.json`, with the inputs, hashes and corresponding Electron frame names.

The native test draws a plugin viewport with Apple's system font and the same semantic renderer used by the Vault. It opens the two dialogs by delivering the button's click event directly. The companion `scripts/test-plugin-react-source.sh` exercises pointer hit-testing in the whole shell. The captures cover empty-profile home and dialog states only. They do not prove visual parity, database access, monitoring refresh or end-to-end keyboard interaction.

The headless capture enables reduced motion so a wheel event cannot capture a partially faded scrollbar. The normal application still follows the system settings. The viewport measures 1100 or 760 by 760 logical pixels at scale 2. The default renderer uses Snow and Midnight in English. The build fixes JavaScript wall time to 2026-12-19T12:00:00Z and the test uses UTC, a seeded scheduler and no advancement of GPUI's animation clock. The backend still uses real time for work deadlines. The test waits for stable view state and decoded images, then checks the view and last tree are released after disabling the plugin.

## English and Simplified Chinese

The default run stays in English. Set `NETCATTY_BASELINE_LOCALE=zh-CN` for Simplified Chinese. Use a different output folder for each language. Each native run checks the actual localized control that opens the dialog and the translated text inside the dialog, then writes 16 images. Chinese filenames have the suffix `-zh-CN.png`. An older English-only binary therefore cannot produce a valid Chinese manifest.

```sh
# Run from the GPUI checkout. Set NETCATTY_TEST_BINARY to reuse a current build.
bash scripts/plugin-baseline/reference.sh
NETCATTY_BASELINE_LOCALE=zh-CN bash scripts/plugin-baseline/reference.sh
bash scripts/plugin-baseline/gpui/capture.sh
NETCATTY_BASELINE_LOCALE=zh-CN bash scripts/plugin-baseline/gpui/capture.sh
```

For a controlled language comparison use `NETCATTY_BASELINE_LOCALE=both bash scripts/plugin-baseline/gpui/capture.sh` instead of the last two commands. It builds each package once, reuses the exact same archives for both locales and checks all 16 pairs for matching package hashes, differing images and identical geometry. Pass `target/gpui-baseline-both/en` and `target/gpui-baseline-both/zh-CN` as the respective native directories below. With a custom `NETCATTY_BASELINE_OUT`, these two subdirectories are created beneath the supplied path.

Each reference run prints a new folder. Use the first one as `REFERENCE_EN` and the second one as `REFERENCE_ZH`. If Vite needs a different Node executable, set `NETCATTY_VITE_NODE` for the reference script. The default Electron reference still has all 96 frames, including the original database regression's live switch to Chinese toward the end. The separate Chinese run captures the same 16 checkpoints as GPUI, starting both plugins in Chinese. It instruments a temporary copy of the upstream database harness for the welcome and engine picker steps. It leaves plugin sources unchanged. The monitor replay still exercises all 15 checkpoints and 100 reopen cycles in each theme. Electron verifies the paired labels inside the actual rendered plugin before recording each frame.

```sh
node scripts/plugin-baseline/check-reference.mjs "$REFERENCE_EN"
node scripts/plugin-baseline/check-reference.mjs "$REFERENCE_ZH"
../netcatty/node_modules/.bin/electron scripts/plugin-baseline/compare.cjs "$REFERENCE_EN" target/gpui-baseline target/gpui-diff-en --record-only
../netcatty/node_modules/.bin/electron scripts/plugin-baseline/compare.cjs "$REFERENCE_ZH" target/gpui-baseline-zh-CN target/gpui-diff-zh-CN --record-only
```

Use `--record-only` for routine comparisons. This still checks language, dimensions, hashes and all 16 frames. Review the result at normal scale alongside the interaction replay. Small visual offsets that do not affect readability or operation are acceptable under the [visual acceptance criteria](../../../research/PLUGIN-REACT-DESIGN.md#界面验收尺度). Clipping, overlap, incorrect hit targets and changes in behavior still fail. Omit the flag for an exact pixel comparison when diagnosing differences.

## Bilingual review index

After both locale comparisons have produced their reports, supply the parent
directories in pairs. Each pair starts with the Electron reference and ends
with the GPUI capture including its two diff directories.

```sh
node scripts/plugin-baseline/gpui/review.mjs "$out/review.json" \
  "$connections" "$forms" "$history" "$tools" "$popover" "$context" \
  "$bi" "$chart" "$monitor" "$fleet"
```

The index checks both languages, both themes, both widths, normal timer speed,
the reference clock, package consistency within each plugin, and image hashes.
It records the paths and hashes of the source reports and all three images for
each pair. The Monitor capture uses its fleet fixture. The database package is
shared across the other four sets. An existing index is never overwritten.
This checks the evidence set. Review the images and replay behavior separately.

## Reference colors

Capture the reference in sRGB. The Electron baseline builder shared by
`reference.sh` and the workbench forms, and the separate graph builder, pass
`--force-color-profile=srgb` when launching Electron. On macOS setting this
switch only inside the main script can leave the monitor profile active during
compositing. Converting the finished PNG cannot undo how transparent layers
were blended.

`compare.cjs` records SHA-256 hashes of the encoded PNG color chunks under
`colorTags` in each result. An empty object means the file has no color tags.
Different tags trigger a warning, not a change to pixel comparisons or their
exit status. Tags alone cannot establish the compositing space. When checking
older captures, keep the original output and generate a fresh reference in a
new directory. Run `node --test scripts/plugin-baseline/png-color.test.cjs` to
check the metadata reader.

## Record memory while opening and closing views

Build the original plugins and independent example once. Use the same binary and
archives across runs. Supply the two clean source checkouts at the revisions in
the design document with their dependencies installed. Source paths below are
relative to the GPUI checkout. The output directory must be new.

```sh
export NETCATTY_TEST_BINARY="$(CARGO_NET_OFFLINE=true python3 -B scripts/dev-macos.py test --offline --print-test-binary | tail -1)"
export NETCATTY_SOURCE_PACKAGES="$(mktemp -d "$PWD/target/plugin-measure.XXXXXXXX")"
export NETCATTY_CYCLE_OUT="$NETCATTY_SOURCE_PACKAGES/samples"
builder=packages/plugin-sdk/experiments/react-source/build.mjs
node "$builder" "$DATABASE_SOURCE" "$NETCATTY_SOURCE_PACKAGES/database.ncpkg"
node "$builder" "$MONITOR_SOURCE" "$NETCATTY_SOURCE_PACKAGES/monitor.ncpkg"
node "$builder" ../netcatty/examples/plugins/source-notebook "$NETCATTY_SOURCE_PACKAGES/notebook.ncpkg"
python3 -B scripts/plugin-baseline/gpui/cycles.py
```

Each of the three tests starts in a separate process and uses a temporary profile.
The sampler reads that process's resident set from `ps` every ten completed cycles
and saves the samples, elapsed time and package hash in `cycles.json`. The tests
also check that old trees and the final mount are no longer held. An absent last
sample is recorded as null when the process exits first. This measures the test
process, including its caches and framework. It does not measure a release app's
physical footprint, prove stability under other workloads, or establish a leak
from the difference between two samples.

On macOS, instrumented runs also report allocator blocks, live and reserved
bytes, current physical footprint (`footprintBytes`) and the process lifetime
high water mark (`peakBytes`). Compare like-for-like intermediate samples.
A lifetime peak may stay high after a release.

## Database picker restarts

Use the same binary, database archive and a new output directory as above.
Run `NETCATTY_DATABASE_RESTARTS=1 python3 -B scripts/plugin-baseline/gpui/cycles.py`.
Each of the 100 rounds opens the picker, filters the list, cancels, disables
the package and waits for the old tree, mount and streams to be released.
It enables the package again and checks the fresh page before sampling.
The picker does not connect to a server. Run database fixture tests separately.

## Command palette keyboard cycles

Use the database archive and test binary above. The first click establishes
the return focus. Alternate Ctrl+K and Cmd+K to open, type a search term,
and close with the same shortcut. Each of the 100 rounds checks that the old
tree, native inputs and focus have been released and focus returned to the
button. The idle samples are taken every ten rounds in a single window.

```sh
NETCATTY_PALETTE_CYCLES=1 NETCATTY_CYCLE_OUT="$NETCATTY_SOURCE_PACKAGES/palette-samples" \
  python3 -B scripts/plugin-baseline/gpui/cycles.py
```

## Full panel edits and restarts

Use the original monitor archive and the test binary above. This mode creates,
edits, switches, cancels, duplicates and deletes test panels, reloads storage
after disabling the plugin, and verifies the empty state. The test uses an
isolated profile without host credentials. Host selection and the separate
card workflow are covered by `scripts/plugin-baseline/monitor/panels.sh`.

```sh
NETCATTY_PANEL_CYCLES=1 NETCATTY_CYCLE_OUT="$NETCATTY_SOURCE_PACKAGES/panel-samples" \
  python3 -B scripts/plugin-baseline/gpui/cycles.py
```

Each shell cycle checks release before processing pending frame callbacks.
Only then does the test advance the caret and idle timers, deliver a synthetic
frame and drain temporary macOS objects, as in a native event loop. Compare
active allocation counts and bytes after warmup as well as resident memory.
Do not compare a manual-draw run with no frame delivery to a native window.

## Graph viewport and interrupted drags

Use the original Database source and test binary from the steps above. The
fixture loads the original graph component, translations, styles and layout
code for three fixed nodes and two directed relationships. It needs no network,
database credentials or user profile.

```sh
export NETCATTY_SOURCE_PACKAGES="$(mktemp -d "$PWD/target/plugin-graph.XXXXXXXX")"
node scripts/plugin-baseline/db/graph-package.mjs "$DATABASE_SOURCE"
bash scripts/plugin-baseline/db/graph-check.sh "$NETCATTY_TEST_BINARY"
NETCATTY_GRAPH_CYCLES=1 NETCATTY_CYCLE_OUT="$NETCATTY_SOURCE_PACKAGES/drag-samples" \
  python3 -B scripts/plugin-baseline/gpui/cycles.py
```

The graph loop checks that the previous mount, tree and pointer capture
are released before advancing the test clock by three seconds. Each full
replay drains temporary macOS objects before sampling. The last sample follows
window close and plugin disable. Compare rounds 10 through 90 separately.

The first command builds fresh Electron references at both 87% and 104% zoom.
The comparison checks for overlapping nodes, incorrect centers or radii, line
gaps and missing arrows. It records raw differences in comparison.json. Pass
`--strict` to graph-check.sh for exact pixel equality. The standard check
uses the explicit limits in graph-compare.cjs. Each run also wheels back to 87%,
clicks the first node to reveal the relationship label and drags it to another
position, checking its pixels at the source and destination. The selected
frame is a separate comparison against the settled Electron selection.
It checks both tilted labels for ink position, angle and overlap before
the drag. Only the original unselected frames require unobstructed lines.

For the extended replay, set `NETCATTY_GRAPH_KEYBOARD=1` before **both**
graph-package.mjs and graph-check.sh. Build in a fresh package directory.
The extra frames cover keyboard movement, overlapping nodes, tab navigation,
a pan whose final position arrives only on release, and a double click.
The event trace must include both selection callbacks before expansion.
A final drag holds the primary button while releasing the middle button.
Check that the node continues moving until primary release. The cancellation
case uses touch cancellation in Electron and Escape plus late release in GPUI.
This uses the original UI with fixture data. Live database checks run separately.

The separate drag run uses the same window and process for 100 iterations.
It closes the graph during a drag and checks that pointer capture, page and
rendered tree are released before reopening it. The last iteration closes the
window and disables the plugin while a drag is in progress.

## Automatic table columns

From the GPUI root, use the pinned V1 database checkout and run

```sh
node scripts/plugin-baseline/measurement/table/check.mjs "$DATABASE_SOURCE"
```

Export `NETCATTY_TEST_BINARY` first. The replay verifies the source hashes,
uses the original markup and styles with two offline column samples and
checks five widths in both themes. The output folder contains the input
hashes, both sets of images, cell positions and comparison.json. The
geometry limits allow small offsets and do not imply identical screenshots
or a live database connection.

## Connection forms

Run with the clean database source at the pinned revision (the default is
`target/v1-design/database`, with dependencies installed). The Electron replay
runs in a private directory. The optional first argument to
`connection-reference.mjs` overrides the source directory.

```sh
node scripts/plugin-baseline/db/connection-reference.mjs
# Use the printed "Connection references" directory as REFERENCE_FORMS.
export NETCATTY_BASELINE_OUT="$(mktemp -d "$PWD/target/connection-capture.XXXXXXXX")"
NETCATTY_BASELINE_LOCALE=both NETCATTY_BASELINE_FORMS=1 bash scripts/plugin-baseline/gpui/capture.sh
for lang in en zh-CN; do
  ../netcatty/node_modules/.bin/electron scripts/plugin-baseline/compare.cjs \
    "$REFERENCE_FORMS/$lang" "$NETCATTY_BASELINE_OUT/$lang" "$NETCATTY_BASELINE_OUT/diff-$lang" --record-only || exit 1
done
```

These 64 frames cover the welcome screen, engine picker, graph and relational
tabs and the tops and bottoms of the original Neo4j and PostgreSQL forms. The
comparison checks text contrast at the prefilled name, a change after scrolling
and a stationary page behind the drawer. Remove `--record-only` to require
exact pixel equality. These checks do not open any database connections.

The native shell test in `scripts/test-plugin-react-source.sh` additionally
clicks through to Neo4j, toggles the read-only text and checkbox, edits a name
with English and Chinese text, tabs in both directions, changes protocol and
checks the default port, then cancels. Each reopen must start with a clean
draft and the previous input controls, focus and tree must be released.
To run 100 repetitions with memory sampling, reuse the binary and source
package directory from the memory section above.

```sh
NETCATTY_CONNECTION_CYCLES=1 NETCATTY_CYCLE_OUT="$NETCATTY_SOURCE_PACKAGES/form-samples" \
  python3 -B scripts/plugin-baseline/gpui/cycles.py
```

Set `NETCATTY_CONNECTION_ROUNDS=200` to extend the same process. Accepted
counts run from 100 through 1000 in steps of ten. On macOS each checkpoint
also records the number of live allocations, live bytes and reserved bytes
across all malloc zones after input release. The host process and the
allocator may retain reusable storage. Compare the trend with the short
replay in a separate process, not with its absolute memory footprint.
For stack inspection only, `NETCATTY_PROFILE_DRAFTS=1` on the four-round
test pauses for six seconds after cancellation one and four. Do not enable
stack logging when measuring ordinary memory usage. This test deliberately
checks the old view, focus, and controls before advancing the test clock by
one second. Otherwise the simulated 300/500ms caret deadlines never expire.
The database picker, monitor, notebook and fieldbook replays use the same
clock advance.

For a separate stack comparison on a Mac with profiling access, use the
same environment as above, with the long-run variables unset. Capture only
the isolated test process. The raw reports can exceed 150 MB per checkpoint.

```sh
(
  unset NETCATTY_CONNECTION_CYCLES NETCATTY_CONNECTION_ROUNDS
  out=$(mktemp -d "$PWD/target/caret.XXXXXXXX")
  echo "$out"
  MallocStackLogging=lite NETCATTY_PROFILE_DRAFTS=1 SEED=0 TZ=UTC \
    "$NETCATTY_TEST_BINARY" --ignored --exact \
    shell::plugin_settings_tests::source_connection::original_neo4j_protocol_edit_cancel_reopen_and_release \
    --test-threads=1 --nocapture >"$out/replay.log" 2>&1 &
  pid=$!
  for n in 1 4; do
    until grep -q "cancelled draft $n " "$out/replay.log"; do
      kill -0 "$pid" 2>/dev/null || exit 1
      sleep 0.2
    done
    sleep 1
    malloc_history "$pid" -allByCount | gzip >"$out/$n.log.gz"
  done
  wait "$pid"
)
```

Compare live allocations attributed to `blink_cursor` → `BackgroundExecutor::timer`
→ `test_scheduler`. Count the timer entries separately from their backing
collection. A single resizable allocation for the collection can remain.
Symbol names and allocation sizes depend on the compiler and OS.

## Focused text and independent scrolling

The same shell script opens the bundled, offline SQLite sample from the
original workbench, checks the three tables and a nonempty query area,
clicks the native field, and checks that the reference query reaches the
plugin. It disables the plugin with the cursor still inside the field and
asserts the field has been released. It does not run the query or use a
database file from the user profile.

The independent Fieldbook fixture verifies header and body alignment, a
spanning cell, painted bar dimensions, scrolling between both ends of a
3,000-row list, multiline composition, and keyboard dismissal while focused.
Run the following after setting the variables in the memory section.

```sh
node "$builder" scripts/plugin-baseline/fieldbook "$NETCATTY_SOURCE_PACKAGES/fieldbook.ncpkg"
NETCATTY_FIELDBOOK_CYCLES=1 NETCATTY_CYCLE_OUT="$NETCATTY_SOURCE_PACKAGES/field-samples" \
  python3 -B scripts/plugin-baseline/gpui/cycles.py
```

Each sample is taken after ten more focus and dismissal cycles. Separate
weak references check the old field after every dismissal. A flat process
memory curve on its own could miss a single retained input.

### SQLite sample viewport

Run the sample separately from the connection forms. The reference run prints
its own directory. Use that directory as SAMPLE_REFERENCE in the comparison.

```sh
node scripts/plugin-baseline/db/sample-reference.mjs
NETCATTY_BASELINE_OUT="$PWD/target/native-sample" NETCATTY_BASELINE_LOCALE=both \
  NETCATTY_BASELINE_SAMPLE=1 bash scripts/plugin-baseline/gpui/capture.sh
for locale in en zh-CN; do
  ../netcatty/node_modules/.bin/electron scripts/plugin-baseline/compare.cjs \
    "$SAMPLE_REFERENCE/$locale" "target/native-sample/$locale" \
    "target/native-sample/diff-$locale" --record-only
done
```

Each language covers 12 native frames across the home, sample connection,
and changed query states. The native capture sends a change through the view
event channel and waits for the original plugin to return the exact query.
The shell test separately types through the native field. The comparator
checks all three row counts against the reference sidebar positions before
measuring the full image. The fourth Electron frame, the query result grid,
still has no native equivalent here.

### Tools and query history

Use the "history references" directory printed by the first command as
`HISTORY_REFERENCE`. These tests start with an empty isolated profile.
The fixtures do not execute any queries.

```sh
node scripts/plugin-baseline/db/history-reference.mjs
NETCATTY_BASELINE_OUT="$PWD/target/native-history" NETCATTY_BASELINE_LOCALE=both \
  NETCATTY_BASELINE_TOOLS=1 bash scripts/plugin-baseline/gpui/capture.sh
for locale in en zh-CN; do
  ../netcatty/node_modules/.bin/electron scripts/plugin-baseline/compare.cjs \
    "$HISTORY_REFERENCE/$locale" "target/native-history/$locale" \
    "target/native-history/diff-$locale" --record-only
done
```

Each language has 16 frames. Open Tools, select Query History, then close
the drawer. Check each menu icon and label against the measured Electron
rectangles, verify the drawer edge, labels, close button and hint, and
require an exact match with the starting image on close. Generate a fresh
reference with `welcomeLayout` measurements. The comparison checks the first
four card edges within two device pixels and the four ink bounds of every
description line within three device pixels at 2x. At 760 the open drawer
leaves a 29px text column, with clipping inside the right padding. At 1100
the Chinese description takes four lines and the English one takes three.
These are regression checks. All pixel differences still count, even when
the bounds checks pass. The native shell
test in `scripts/test-plugin-react-source.sh` additionally checks focus,
resize, outside clicks, repeated activation, Escape and teardown.

The macOS references use `system-ui`. The old `-apple-system` alias
silently selected Helvetica in the test window. Both capture paths now
measure the advance of “Query History” at 12px before comparison. Recreate
both sets of images if the font metric is missing or mismatched. The
reference also reads the theme radius from the app's own boot styles.
These tests cover the system-font setting, not all user-selected fonts.

### SQLite context menu

Use the same pinned sources and toolchain as for the SQLite sample viewport.
The first command prints a new reference folder. Set CONTEXT_REFERENCE to
that folder. Both sides target the customers label at (125, 243) and the
outside blank area at (40, 490). The pointer stays over the row on Escape.

```sh
node scripts/plugin-baseline/db/popover-reference.mjs
NETCATTY_BASELINE_CONTEXT=1 NETCATTY_BASELINE_LOCALE=both \
  NETCATTY_BASELINE_OUT="$PWD/target/native-context" bash scripts/plugin-baseline/gpui/capture.sh
for locale in en zh-CN; do
  ../netcatty/node_modules/.bin/electron scripts/plugin-baseline/compare.cjs \
    "$CONTEXT_REFERENCE/$locale" "target/native-context/$locale" \
    "target/native-context/diff-$locale" --record-only
done
node --test scripts/plugin-baseline/db/*ink.test.cjs
```

The 24 frames per language cover welcome, connected, right-click, outside
dismissal, reopen and Escape. Check all four edges, all twelve ink bounds,
two danger colors, the visible success dot and restored navigation. The
Electron renderer replays original plugin snapshots and verifies actual
mouse and keyboard events against the trace. The native run delivers these
events to the loaded plugin. Full-page differences remain in comparison.json.
Omit --record-only to fail on any changed pixel.

With the same database.ncpkg and test binary as for the connection cycles,
use a fresh output folder for each run.

```sh
NETCATTY_CONTEXT_CYCLES=1 NETCATTY_CYCLE_OUT="$PWD/target/context-cycles" \
  python3 -B scripts/plugin-baseline/gpui/cycles.py
```

The shell test opens the menu from an offset viewport while the query has
focus. Every close must release the old tree and leave the draft unchanged.
After 100 alternating Escape and outside-click dismissals, choose Generate
SELECT once and assert the new query names the intended table. No command
is executed and the temporary profile is removed after disabling the package.

## Sample query, chart and dashboard

Use the same pinned V1 sources for the two runs. Set NETCATTY_VITE_NODE
if Vite needs a different Node executable. Use the new output directory
printed by sample-reference.mjs as the first argument to compare_sample.

```sh
export NETCATTY_BASELINE_CHART=1 NETCATTY_BASELINE_EXPORT=1
node scripts/plugin-baseline/db/sample-reference.mjs
export NETCATTY_BASELINE_OUT="$PWD/target/plugin-baseline/sample-native"
NETCATTY_BASELINE_LOCALE=both bash scripts/plugin-baseline/gpui/capture.sh
compare_sample() {
  for lang in en zh-CN; do
    ../netcatty/node_modules/.bin/electron scripts/plugin-baseline/compare.cjs \
      "$1/$lang" "$NETCATTY_BASELINE_OUT/$lang" \
      "$NETCATTY_BASELINE_OUT/diff-$lang" --record-only || return 1
  done
}
```

Each language has 24 pairs across two themes, two widths and six steps.
Native also clicks a bar with a platform mouse event and checks the filter
before pinning. The saved dashboard must contain the query without a copy
of its rows. This uses the offline SQLite demo. Record-only comparison
reports differences without enforcing pixel equality.

The dashboard comparison also measures both edges of the filled action at
the end of the toolbar at 2x. The narrow window wraps that action to the
next row. Either edge moving by more than one device pixel fails the run,
including in recording mode. The two bounds are saved as `dashboardAction`
in comparison.json. Run `node --test scripts/plugin-baseline/db/dashboard-ink.test.cjs`
to exercise shifted, compressed and missing actions.

Run this capture separately from other heavy test suites. The reference
dashboard includes the original short-lived connection notice. The test
rejects late captures where the notice has already disappeared.

For the scrollbar replay, also export `NETCATTY_BASELINE_SCROLLBARS=1`
**before both captures** above. Use new output folders. Run the following
in addition to the ordinary full-frame comparison. Pass the bilingual
reference root printed by sample-reference.mjs.

```sh
../netcatty/node_modules/.bin/electron scripts/plugin-baseline/db/scrollbar-compare.cjs \
  "$REFERENCE_ROOT" "$NETCATTY_BASELINE_OUT"
```

The same comparison checks that the horizontally scrollable toolbar,
active editor line, result divider and chart frame are at their original
heights in the eight chart captures. An invisible scrollbar must not
reduce the height of the toolbar.

The two windows receive pointer events over the dashboard content, over
the thumb, along a 100px drag, then outside the scroll area. Together with
the resting image this checks 40 pairs. It compares the visible extent
on the thumb centreline exactly. The maximum channel difference is 1/255
except at the first and last painted rows of the rounded ends (3/255).
At 760px, the resting dashboard also checks both result-pane thumb
centreline endpoints against the reference, including the pinned heading
and the reserved corner. The test uses the standard two-row demo results
and the 2x system scrollbar colors. These checks do not qualify text or
other pixels elsewhere in the viewport.

The default `NETCATTY_BASELINE_TIMER_SCALE=1` leaves timers alone. For
diagnosis only, a fixed-clock preview can multiply JavaScript delays by
an integer from 2 through 10. The manifest records this setting. Such a
capture cannot replace an unscaled run for acceptance. No scaling is
allowed in a release build.

With NETCATTY_BASELINE_EXPORT=1 the native test also clicks both export
buttons and validates the encoded images before simulating cancellation.
Only the isolated output directory receives SVG and PNG files. The source
smoke suite additionally exercises an approved read, a denied action,
chart creation, pinning and opening the query against a local model fixture.

### Result toolbar keyboard replay

Use the same V1 database checkout and Node environment as the chart
recording. The reference command prints the new reference directory.
Supply that directory as the first argument to the last command.

```sh
node scripts/plugin-baseline/db/result-focus-reference.mjs target/v1-design/database
out="$(mktemp -d "$PWD/target/result-focus.XXXXXX")"
NETCATTY_BASELINE_LOCALE=both NETCATTY_BASELINE_SAMPLE=1 \
NETCATTY_BASELINE_RESULT=1 NETCATTY_BASELINE_RESULT_FOCUS=1 \
NETCATTY_BASELINE_OUT="$out" bash scripts/plugin-baseline/gpui/capture.sh
../netcatty/node_modules/.bin/electron scripts/plugin-baseline/db/result-focus-check.cjs \
  "$reference" "$out"
```

The native replay clicks the first result tab and uses five Tab and five
Shift+Tab key presses. In each language, width and theme the comparison
checks the table movement when entering the filter, reaching Export,
returning to the filter and returning to the first tab. It measures the
outline on the transparent button independently of the table. The recorded
pixel tolerance allows up to three logical pixels of horizontal movement
difference for scrolled content. Stationary frames and the final return
require zero displacement. See result-focus.json for the measured values.
This check supplements the regular chart and dashboard comparisons.

### Inspect the editable search bar

Use this separate SQLite sample run for the GPUI-only replacement overlay.
The original workbench uses a separate Chinese input example in
the interactive test. Check that the first `c.tier` stays highlighted while
the replacement field has focus. The capture fills `c.name` and
stops before any replacement or query execution. The extra PNGs are for
visual inspection and do not count toward paired Electron comparisons.

```sh
NETCATTY_BASELINE_SAMPLE=1 NETCATTY_BASELINE_REPLACE=1 \
NETCATTY_BASELINE_LOCALE=both NETCATTY_BASELINE_OUT="$PWD/target/replace-$(date +%s)" \
bash scripts/plugin-baseline/gpui/capture.sh
```

Run `bash scripts/test-plugin-react-source.sh` separately to exercise the
actual native keyboard, composition, edit, undo, redo and close paths.
The SQLite test checks case-sensitive and whole-word searches, preserves
case when replacing and reads back `key KEY Key user_id id2`. Run
`bash scripts/plugin-baseline/notebook/check.sh` for the independent field.

## Shared host controls

Run `bash scripts/plugin-baseline/gpui/shared-ui.sh` on macOS from the GPUI root.
Pass the path to an existing GPUI UI-test binary as the first argument to reuse it.
The script uses a disposable profile and self-contained third-party packages.
It checks settings edits, reset, revocation, 100 reopen cycles, session-specific
terminal mounts, retries, badge and language changes, view ordering, and input
validation. Additional installed packages exercise all six view locations,
including 100 cycles of opening and closing contributions, repeated activation,
guest cleanup, keyboard search and disabling a package. A command package tests
normal and alternate actions via mouse and keyboard for 100 cycles, checking that
all 400 panels are released. The alternate command uses a host confirmation
dialog. Both responses are checked, plus disabling the plugin during a prompt.
A conditional menu entry appears when a guest sets its own key and disappears
when the worker closes. A shortcut fixture checks context, native shortcuts,
text input and stale entries after disable. The three additional installed menu
packages exercise host right-click, terminal right-click, toolbar, status bar
and application entries through the same command dispatcher. Each runs for
100 cycles. Set `NETCATTY_MENUS_ONLY=1` for just these three. All nine
installed-package cases run under the system leak checker on macOS. Inspect the output logs for platform restrictions and memory samples.
A passing run only covers these paths.

Use `NETCATTY_COMMAND_CYCLES=100 bash scripts/plugin-baseline/application-menu.sh`
for a separate AppKit run. It uses the application's own menu in an isolated
process without global mouse or keyboard input. The application menu test in
`shared-ui.sh` exercises the in-window alternative, including Alt-click.
The shared image preview lifetime check is
`python3 -B scripts/regression.py --offline --only ui preview::`.
