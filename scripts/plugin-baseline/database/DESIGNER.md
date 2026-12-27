# Database 0.3.6 create table drawer

Run from the GPUI checkout on macOS with the normal Electron baseline dependencies, a Node version supported by the SDK and Python with Pillow. The runner uses a clean archive of Database commit `cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad` for both renderers. It opens only the bundled in-memory SQLite sample. There is no host database file, saved account or network connection.

```bash
bin=$(python3 -B scripts/dev-macos.py test --offline --print-test-binary | tail -1)
export NETCATTY_VITE_NODE=/usr/local/bin/node PYTHON=/usr/local/bin/python3
scripts/plugin-baseline/database/designer-check.sh "$bin"
```

The runner prints a new output directory. Pass the saved `designer-reference.*` directory as a second argument to repeat only the native run against prior Electron captures. To check a single run that already has a native log and captures, use the command below.

```bash
"$PYTHON" scripts/plugin-baseline/database/designer-check.py "$reference" "$native" --one en 760 light
```

## Coverage

- Both locales (`en`, `zh-CN`), themes (light, dark) and viewport widths (760 and 1100) use a height of 760 and 2× sampling. Each case pairs three screenshots of the open drawer, after adding a column and after editing a foreign key.
- The original plugin regression uses its own isolated React test environment and sql.js. It builds the page once per locale and theme. Electron renders those snapshots at both widths. For each pair the script also clicks a real button in the isolated Electron renderer, checks that the expected event arrives once and verifies its target against the original action journal.
- GPUI drives the context menu and drawer by pointer at each width, requires focus before text input, creates the table and checks that the 16 form fields are released. The shared viewport test also closes the window and verifies release of the mount and final view tree.
- Both sides execute the preview through the submit button, then read back column names, types, primary key and the relation from SQLite metadata. The comparison requires identical read-only SQL at each checkpoint. It checks the control centers against the button hit area, and checks visible text inside each unfocused name and type field. It measures image ink separately from stored values so an empty-looking field fails even when the SQL is correct. The narrow V1 layout leaves only enough room for a prefix. This check does not require a full value to fit or exact glyph matching.
- `designer-matrix.json` includes per-field ink counts, image identities, control offsets and SQL. A field with less than 24 contrasting pixels at 2× fails. The tested original narrow fields contain at least 49. The old GPUI build yielded zero for both edited names after blur and 6–9 for their types.

## Original React test limitation

The original development regression can clear the input event target before the deferred column update reads it. To reproduce the direct edit sequence run the full command above with `NETCATTY_DB_DIRECT_EDIT=1` and no saved reference. On the tested revision it stops while renaming the second column in `AuxDrawers.tsx`. This observation is specific to that development harness.

For paired captures the Electron fixture exercises the plugin's existing locale-change listener before each column and foreign-key edit and restores the original language before typing. This produces a fresh render without modifying the plugin, its events or SQL. GPUI uses the direct edit sequence throughout. The paired result covers the visible page, renderer hit targets, edits and SQLite output. It cannot establish that the unassisted edit sequence works in a shipping Electron build.
