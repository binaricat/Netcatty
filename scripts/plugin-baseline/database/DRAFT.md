# Neo4j draft

Run from the GPUI checkout with the same requirements as the
[engine picker](README.md). The first command tests the image checks. The
second makes a fresh Electron reference from the original Database 0.3.6
harness and renderer. The third runs the native app test eight times. Supply
the resulting two directories to the comparator. Use a fresh native
directory per run. The examples refer to the first passing run.

```sh
node --test scripts/plugin-baseline/database/draft-compare.test.cjs
node scripts/plugin-baseline/database/draft-reference.mjs
NETCATTY_SOURCE_PACKAGES="$PWD/target/plugin-baseline/events116" \
  scripts/plugin-baseline/database/draft-capture.sh target/plugin-baseline/test116 target/plugin-baseline
node scripts/plugin-baseline/database/draft-compare.cjs \
  target/plugin-baseline/draft-reference.h5PGma target/plugin-baseline/draft-native.TdxQyo
```

Both renderers use the same offline draft, English and Simplified Chinese,
light and dark themes, 1100 and 760 logical pixels wide and 760 tall at 2x.
Electron feeds the original plugin events through a disposable copy of its
test harness and mounts the resulting snapshots in its real renderer. GPUI
opens the real package using isolated storage, activates buttons by their
labels, clicks the native fields by position, edits through their native text
interface, and scrolls with a wheel event. No password is supplied. The test
never selects Test, Save, or Connect.

After welcome and the engine picker, compare these seven frames in every
configuration. The first two screens remain covered by the home and picker
tests.

1. Select the graph category and Neo4j. Check the defaults.
2. Enter `Draft 临时`, `QA / Demo` and port `8765`.
3. Scroll to the end to reveal the full username and password fields.
4. Go back. Confirm that Neo4j remains available in the graph category.
5. Select Neo4j again. Group survives, name and port reset.
6. Close the form without saving.
7. Open a new Neo4j draft. Group is now empty. Close without saving.

GPUI checks that each set of eight native controls is released after leaving
the form. This does not establish long-term memory stability. The comparison
records each frame in `draft-comparison.json`. For a visual mismatch it exits
nonzero and places paired crops in `differences/<locale>` in the native
directory. Missing files or invalid structure stop the comparison immediately.

## Scope and tolerances

- Check every native control's value and placeholder, including off-screen
  controls. For each fully visible control, compare content left, width, and
  vertical center to the Electron input's CSS content box within 2px. The
  controls have different line heights, so do not compare top coordinates
  alone. All eight controls must appear in full across the scroll positions.
- Compare actual foreground ink of populated fields. Accept 55–180% of the
  reference coverage and a width difference up to 5px. This checks for blank
  or clipped text, not character-by-character recognition. Both renderers
  leave the username row partially visible until scrolled.
- Check the selected color outline separately from the disk, using 65–140%
  of the reference outline pixels. Check both edges of the three footer
  buttons and the visible Parse button within 2px. Check the visible final
  protocol digit independently of the surrounding label. Its height must be
  at least 65% of the original and the text edge within 1px. This catches an
  ellipsis replacing the final digit. An additional partial parenthesis
  remains visible in build 115, extending 3.5px beyond Electron.
- Back and closed screens use a full-frame mean absolute byte difference
  limit of 5 as a coarse navigation check. The original step order and
  native control release assertions also cover both transitions.
- With build 112 and its matching package, `draft-native.cUTFgC` exposed 40
  protocol clipping errors and 32 Parse width errors. With build 116 all 56
  paired frames passed, including 232 full field observations, 176 populated
  field ink checks and 152 button measurements. All 40 visible protocol
  labels ended at the same horizontal coordinate as Electron. The updated
  check rejects all 40 before the inset fix (build 115). This does not establish
  pixel identity, successful database connections or persistence.
