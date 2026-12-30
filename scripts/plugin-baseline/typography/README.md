# Inline type and responsive gallery

Run from the GPUI checkout on macOS after preparing the SDK and GPUI test
build as described in the [native capture guide](../gpui/README.md).

```sh
NETCATTY_TEST_BINARY=/path/to/test-binary bash scripts/plugin-baseline/typography/check.sh
```

The same component and stylesheet render once through React DOM in an
isolated Electron window and once through a source package in GPUI. The
native test clicks the semantic button and checks disposal. At 2x scale,
a banner covers all four tracks, then fits in one of three columns when
the fourth is empty. The checks read actual pixels for the banner edges,
first tile width, slant direction, strike length and both digit advances
(within one physical pixel). They also check the centered button caption,
the right edge of an empty hint and its matching filled value, and the
clip edge of a long search hint (within two physical pixels). The strip with the
fixed-width input checks its wrapper twice. The marker after the field
must stay at x=504 by default and move to x=416 with an explicit zero
minimum width. The computed progress bar moves from x=36 to x=108,
doubles from 160 to 320 physical pixels and grows from 12 to 36 pixels high.
The empty table tests separate borders with horizontal and vertical spacing,
merged cells, and changing to zero spacing. Pixel runs must agree exactly in
both engines. The build report must list all three runtime length checks
and no unresolved styles. See the printed output directory for both
pairs of screenshots, absolute pixel differences, and readings.json.
These checks establish the listed features only, not full screenshot equality.

The checkbox strip has five sizes (13, 14, 16, 20 and 50 logical pixels)
and four variants including disabled and automatic accent. Both themes
are checked before and after clearing the marks. The 80 samples in
`checks.json` compare center, edge, fill and tick coverage with the
browser. The cleared state must have no residual ink. Original plugin
keyboard and pointer coverage is in [Monitor](../monitor/README.md#checkboxes).
