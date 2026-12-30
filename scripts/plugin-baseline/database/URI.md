# URI parsing and password display

Use the same prerequisites as [the draft comparison](DRAFT.md). Run from the
GPUI checkout with an isolated original Database 0.3.6 checkout. This test
never saves, tests or opens a connection. Use only the supplied synthetic
fixture. The original Electron harness serializes input events and values
into local snapshots, including the fake password probes. Never adapt it to
capture a real connection string.

```sh
node --test scripts/plugin-baseline/database/uri-compare.test.cjs
node scripts/plugin-baseline/database/uri-reference.mjs
NETCATTY_SOURCE_PACKAGES="$PWD/target/plugin-baseline/events119" \
  scripts/plugin-baseline/database/uri-capture.sh target/plugin-baseline/test119 target/plugin-baseline
```

Pass the freshly generated directories to the comparator. It writes
`uri-comparison.json` in the native directory, without field values. The
Electron reference may be reused if the original checkout, harness,
renderer and themes remain unchanged.

```sh
node scripts/plugin-baseline/database/uri-compare.cjs \
  target/plugin-baseline/uri-reference.p3FcJs target/plugin-baseline/uri-native.X3M0J2
```

## What to expect

The original harness sends events to the real plugin, then a private
Electron window renders the plugin's snapshots. The GPUI capture uses the original
button labels and native field edits in a new temporary profile. It checks
that the host releases all observed native input controls upon leaving each
form. Neither run needs the user's data or any external database.

1. Open Neo4j, enter a URI with a nonnumeric port at a reserved host and
   parse it. Show the original invalid-format error and preserve defaults.
   The original plugin returns this error in English even in Chinese.
2. Parse a valid URI in the same draft. Check decoded user, port, database,
   host and TLS. The original keeps the URI in a plain text field. The
   fixture checks this explicitly, then clears it before capturing a valid
   form. This does not make the original URI field secret.
3. Scroll to the password field and compare two different synthetic inputs
   with the same length. Require six distinct visible mask glyphs. Compare
   the pixel footprints within each renderer to reject value-dependent
   output. An empty or clipped field cannot count as successful masking.
4. Return to the picker and reselect Neo4j. The original restores the
   default port but retains the in-progress password. Closing the drawer and
   starting over must clear it. Do not infer that other plugin printouts or
   storage are redacted based on this one password-field check.

The 48 pairs cover six stages, English and Chinese, dark and light, and
1100×760 and 760×760 at 2x. Only fully visible populated fields are sampled.
The comparison checks ink coverage and width against Electron. It does not
attempt optical character recognition or pixel identity across platforms.
