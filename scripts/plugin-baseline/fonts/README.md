# macOS font lookup and plugin windows

Run `bash scripts/plugin-baseline/fonts/check.sh` on macOS after fetching the
workspace dependencies. Each of two font families goes through 100 rounds in
an isolated process. Alternate collection-first and array-first destruction,
then check that the descriptors are still readable and the match count stays
stable. The test fails on a nonzero leak report, crash or broken lookup.

To check Database, Monitor and the unmodified graph component as well, pass
the GPUI test binary, a directory containing both original packages, and the
graph package directory produced by `db/graph-blur-check.sh`.

```sh
bash scripts/plugin-baseline/fonts/check.sh "$TEST_BINARY" "$SOURCE_PACKAGES" "$GRAPH_PACKAGES"
```

The final argument is optional. Run in a clean shell with no other capture
modes active. Each window runs in its own process and uses disposable data.
The graph component fixture uses three static nodes. A clean exit report
does not measure long-running growth or verify other macOS releases.
