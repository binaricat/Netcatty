# Plugin input in a native macOS window

From the GPUI repository, in a logged-in macOS desktop session, run

```sh
bash scripts/plugin-baseline/ime-window/check.sh
bash scripts/plugin-baseline/ime-window/check.sh database
```

Keep the test window in front until it closes. It briefly takes focus.
The script needs the GPUI development toolchain with cached Cargo crates,
Node.js 24.19 or newer, the Electron repository with its JavaScript dependencies
installed, and the chosen plugin repository containing the pinned revision
(Monitor 0.2.6 by default or Database 0.3.6). Use `NETCATTY_HOST_ROOT`,
`NETCATTY_MONITOR_ROOT` and `NETCATTY_DATABASE_ROOT` for non-sibling checkouts.
Set `NETCATTY_IME_BINARY` to reuse a built `verify_plugin_ime` example.

Each run exports a fresh copy of the plugin and uses a private app profile.
The first line of output names the evidence directory under
`NETCATTY_BASELINE_OUT` (default `target/plugin-baseline`). It contains
the source revision, package and executable checksums, build diagnostics
and the text client trace in `run.log`. A failed assertion, timeout,
missing success marker or nonzero app exit fails the script.

Monitor opens New Panel, edits the name and moves focus to the description.
Database opens New Connection, chooses Graph & AI and Neo4j, replaces
the default connection name, then edits Folder / Group. The test does
not save the draft or connect to a database.

By default each edited field receives simulated input method callbacks through the
window's AppKit view. The test checks UTF-16 selection after an emoji,
candidate anchor inside the native window, cancellation by clearing
marked text, Chinese replacement and commit, and focus transfer.
While composing, simulated GPUI Escape and Enter events sent directly to
this window must leave focus, pending text and draft values intact.
Late unmark must not commit twice. Closing with another composition active
must release all observed form inputs, both focus handles, the window,
the view tree and the plugin mount before the plugin is disabled.

This exercises the native text client, rendering and plugin feedback.
The default mode does not drive an input method, verify a system candidate popup or
measure long-term process memory. It sends no global keystrokes and
does not change the clipboard or system input source.

## macOS Simplified Chinese Pinyin

Run separately in an idle desktop session with Simplified Chinese Pinyin
already selected and no pending text in another app. Do not type or change
windows during a run. This check expects the first candidate for
`zhongwen` to be 中文. It fails on other input sources and does not switch
keyboards, edit input settings or send global keystrokes.

```sh
NETCATTY_SYSTEM_PINYIN=1 bash scripts/plugin-baseline/ime-window/check.sh monitor
NETCATTY_SYSTEM_PINYIN=1 bash scripts/plugin-baseline/ime-window/check.sh database
```

The test sends virtual key presses to the dedicated test window. macOS
performs the composition. For each field, it types `zhong`, cancels with
Escape, then types `zhongwen` and chooses the first candidate with Space.
It verifies the pending text, the marked range following the emoji, the
unchanged plugin draft before commit and a single change after selection.
It checks that a new panel in this process appears near the caret during
composition and disappears on cancel, commit and window closure. It never
reads candidate lists. Return while composing `zhong` commits the spelling without
submitting the form. While composing `lin`, focus moves to the next
field. The script checks that the original field commits only once and
the next field starts cleanly. macOS can reuse its panel at blur. The
test tracks that panel until dismissal. It returns to the first field and closes
the window with real uncommitted Pinyin. Monitor must observe five panels
and Database nine. Database additionally scrolls the dialog while `zhong` is pending before Return. On this Mac the open
candidate panel can stay at the old location until the next composition.
Check that the preedit survives, the caret moves, and the next candidate
appears by the new caret.

## Electron reference for system input

From the repository root on an idle Mac with the same input source,
run the two original, bilingual reference roots through the test harness.

```sh
bash scripts/plugin-baseline/ime-window/electron.sh "$FLEET_REF" "$CONNECTION_REF"
```

Use a Node installation with headers, or supply its include directory as
`NODE_INCLUDE`. The script compiles a test-only helper in a fresh output
folder. Only the harness main process loads it. The helper sends the fixed
test keys to the focused Electron window in that process. It aborts if
focus or input source changes. The page stays offline and sandboxed.
Each `system-input.json` records the original English 760-wide light
form's displayed values and events. It checks Space, Return, scrolling
the database form, moving focus during composition, resuming and Escape.
This covers the original renderer with an archived dialog. It records
vertical positions of candidate windows for diagnosis without
reading text inside those windows. Neither form saves a draft or connects
to a server. The headless 16-pair comparison runs separately.

To compare the committed text, scroll distance and release markers, pass
the three output folders printed by the system input tests.

```sh
node scripts/plugin-baseline/ime-window/compare.mjs "$ELECTRON_OUT" "$MONITOR_OUT" "$DATABASE_OUT"
```
