# React source compatibility experiment

This development-only target checks whether unchanged V1 TSX can drive basic GPUI interactions. It is outside the published SDK entry points. Never distribute the output as a replacement for an installed plugin. It retains the source package identity and only covers a subset of the UI.

Build the SDK and CLI with `npm run build:plugin-runtime-deps` from the repository root. The companion GPUI checkout runs `bash scripts/test-plugin-react-source.sh` with pinned sources, temporary directories and isolated profiles. See `research/PLUGIN-REACT-DESIGN.md` there for the baseline and acceptance criteria.

The bundler redirects the JSX and host-react entries to the same React instance, compiles a limited stylesheet subset and emits a fresh semantic package. Basic layout, resizable panes, text, image, button, overlay and input behavior are the scope of this test. Layout, event and CSS support are incomplete. Unsupported advanced controls throw when mounted. Do not forward these to host widgets or branch on plugin identity.

Run `node --test packages/plugin-sdk/experiments/react-source/*.test.mjs` after building the SDK.
The probe writes a diagnostics file next to the requested output with source paths, lines and columns. Repeated uses are counted separately. The static scan assists review and cannot establish that dynamic code is compatible. The release path therefore fails closed while the preview is incomplete. The normal author-facing CLI is unchanged.

For intrinsic JSX inline styles, the preview can check single numeric expressions
in fixed-unit templates for width, height, their min/max variants (px or %),
and individual padding sides (px). It tags the expression in the in-memory
bundle only. The report lists these sites separately under `checkedLengths`.
It does not assume that all values are valid. A non-number, negative value,
non-finite reading, percentage over 100 or size over 65536px fails rendering.
Static analysis without the exact matching build still reports those expressions.
Run `node --test checked-length.test.mjs` here to include retention checks.
When the test worker lacks explicit garbage collection, the same named check
runs in a separate process with collection enabled. A skipped check fails.

The author entry supports automatic JSX and direct React.createElement calls. The stylesheet index filters candidates before matching attributes, ancestry, structural selectors, and conditions. The package requests optional viewport changes and reads the existing environment palette. Dimensions and listeners belong to each mounted instance. The SDK resolves the cascade and emits bounded layout and text properties. Element handlers implement capture and bubbling in the plugin. The native tests exercise dragging both source plugins, double-click collapse and restore, cancellation and unmount. A separate notebook example exercises composition, sequential keyboard navigation, editing and shortcuts. Run `bash scripts/plugin-baseline/notebook/check.sh` in the GPUI checkout. These checks do not establish browser event parity. In particular, a handler in the worker cannot synchronously suppress an arbitrary native key binding. The output check rejects non-basic nodes before the SDK posts a batch. This is an assertion on the SDK. It does not replace the host's independent validation of messages, permissions or resources.

### Native form interaction

An explicit JSX title provides temporary hover text. The preview caps it at
512 Unicode characters and replaces control characters with spaces. It does
not substitute the accessible label for a missing title. A label directly
wrapping a field can focus that field after an uncancelled click. An unrelated
focus change, a replaced field or a different modal invalidates the request.
When a direct input, textarea or select has no explicit accessible name,
the preview reads a bounded caption from plain label text and common nested
text elements. It skips inline hidden content, absolute overlays and click
targets. It cannot infer visibility through arbitrary CSS or components.
Separate label and field elements linked only by ID remain unverified.

Use React's useId for a button id and its matching popover anchor. The
preview uses short identifiers even for long or punctuated view names.
View routing still uses the original instance id. The static check recognizes
imported hooks and simple constant aliases. Dynamic expressions still need
review.

Input, textarea and select handlers receive their own value snapshots on
input and change. A React state updater can read `event.currentTarget.value`
or `event.currentTarget.checked` even when it runs after the handler returns.
This does not keep the control mounted. Ancestor handlers and other event
types still have a current target only during event delivery.

The clear button resets a search without invoking a shortcut. Escape reaches
the local key handler and, unless cancelled, the page shortcut before the
clear event. Focus stays in the field if the page keeps it mounted. Composition,
captured gestures and an open popup take precedence. Single-line fields follow
the default control face unless styled explicitly. The companion typography
probe checks rendered text, including empty hints and search clipping.

A controlled numeric input accepts drafts during editing. Its min, max, step
and required constraints apply on Enter and on a submit button click. Removing
the field releases its registration. Read-only and disabled fields are skipped.
These checks cover numeric controls, not general browser form validation.

### Measured elements

The source renderer exposes a snapshot through an element ref's `getBoundingClientRect()`. Coordinates are relative to the plugin surface. The native side accepts at most 256 measured elements per view and sends changed boxes together. Closing a view detaches the refs and drops their listeners. Source `useEffect` waits for newly mounted refs to receive the first layout, with a 250 ms fallback for views that never paint. Reads before measurement can return zeroes. Layout effects and synchronous browser layout queries are outside this guarantee.

In the original 0.1 host, plugin styles applied to the displayed copy,
while the source element used for measurement was unstyled. For packages
limited to that API range, the build preserves the early return for a
recognized static-position guard on an unstyled, locally scoped element
ref. The build records each site in `staticChecks`. Inline styles, ambiguous
bindings and newer API ranges do not get this substitution. This does
not expose a browser window or a general computed-style API.

The experiment supports wheel callbacks registered on an element using `addEventListener` and `removeEventListener`. The native view routes wheel input to a subscribed element instead of scrolling its parent. Passive listeners, browser default scrolling and global window events still need separate verification. The native measurement example runs with the notebook checks above.

### Projected boxes and view lifetime

The SDK handles translation, uniform scale and rotated solid fills with known
dimensions. Relative offsets move the painted subtree and its hitboxes together.
The wire format bounds filled polygons to three through eight vertices. Rotation
of arbitrary content or text, browser compositing, and transformed hit-testing
of rotated polygons are outside this subset.

For intrinsic JSX transform templates, `checkedTransforms` lists the source
locations where the bundle checks numeric translations and uniform scale.
Each interpolation supplies one number. The function names and units stay
literal. The runtime validates the entire composition against the same bounds
as projection before passing it to the style system. Invalid values fail the
render. Rotated content still requires a separate geometry review. Run
`node --test checked-transform.test.mjs` for the build, bounds and cleanup checks.

During source effects, element events and scoped timer callbacks the preview
build redirects direct window timer calls and pointer listener registration to
the owning view. The view clears these listeners and timers on disposal. This
does not expose a window object, capture input from other windows or implement
browser event options. The GPUI graph check uses a fixed three-node fixture
and exercises a wheel, a click and a captured drag. See the companion checkout
at scripts/plugin-baseline/gpui/README.md for interrupted drag and cleanup tests.

### Text and ordinary JSX tables

A preformatted block retains line breaks and can own a scroll region. Unordered
lists support outside bullets and hidden markers. Direct table rows share column
boundaries across the header and body. The separate-border layout supports one
or two pixel spacings. Each spanning cell includes its interior gaps, and outer
spacing adds to table padding. Collapsed borders remain unsupported.
Column spans, inline widths and ordinary
nested field events work without sending a grid or column schema to the host.
For small auto-layout tables with a fixed strip in a flex row and otherwise
measurable cells, column widths include the longest word, horizontal padding
and fixed boxes. A view measures one set of simple proportional headings at
a time (up to 12 headings and 16 distinct runs). Sibling tables with matching
headings share a result. The temporary labels disappear after measurement
or on unmount. Until measurements arrive, or when the table exceeds these
limits, the layout uses estimated shares and known minimums. This pass is
limited to 256 cells and a traversal budget of 512 steps.
General browser column sizing, row spans, column groups, row components
whose output cannot be inspected, and tables beyond the surface node budget
remain unverified or unsupported. Keep the build diagnostics for these tables.
The independent Fieldbook fixture exercises the header, row and spanning cell
in a native window and renders at most 14 rows of a 3,000-item scrolling list.

### Text edits and view lifetime

The editor uses a controlled multiline field with bounded syntax marks, a
line-number gutter, completion, selection and author callbacks for execution
and formatting. Ctrl/Cmd+F opens literal search. Matching ignores case by
default. Enable Match case or Match whole word to narrow the matches.
Preserve case applies the capitalization of each hit during replacement.
The search bar handles Alt+C, Alt+W and Alt+P respectively, including
Cmd+Option variants when delivered by the host. Use the
disclosure button, Ctrl+H or Cmd+Option+F for replacement. Enter in the
replacement field replaces one hit. Replace all sends one change. Empty
replacements delete matches and dollar signs are literal. Read-only fields
cannot replace. Each search field is limited to 512 UTF-16 units and the
output is checked against 131072 units before it is built. Regex search and
the full Monaco command set are outside this subset.

For a user action that transforms an existing textarea (for example, trimming
a note), update its controlled value and increment the numeric
`data-plugin-edit-request` in the same render. Values from 1 to 2147483647
identify individual edits. Do not increment for ordinary typing, an external
refresh or switching documents. Give different documents different React
keys. GPUI records the changed range as one native undo step. A repeated
request never applies twice. The native field starts fresh before another
scripted edit would take the cumulative changed text over 4 MiB. This is a
limit on scripted edits, not a measurement of all native history storage.

When a registered function returns a React element with the activation
context as a direct prop, the SDK scopes cancellable operations on that
prop to the mount. After synchronous cleanup, later calls from that prop
reject with AbortError. Hiding a view does not close it. Other mounts,
already shared promises and the original activation context used by
background tasks remain independent. This does not capture arbitrary
closures or nested props and does not replace host permission checks.

Unsupported components produce a visible preview error and unmount the
failed subtree. Only SDK-defined component names are shown. The normal
release gate still rejects partial packages.

### Stacking and focus

Absolute siblings use a signed integer layer within their parent. Negative
layers paint before normal children, automatic and zero layers paint after
them, and equal layers keep source order. Keyboard order and React keys are
independent of paint order. The native host compares the ancestors of open
dialogs before choosing a keyboard owner. Decorative boxes with pointer-events
set to none omit pointer subscriptions. An explicitly enabled descendant can
still bubble through that ancestor. This subset does not implement browser
stacking contexts for transforms or in-flow items, or arbitrary hit testing
of native inputs. Keep these cases visible in the style review.

The companion measurement probe mounts four form layouts before testing the
wheel listener. It checks narrow and wide input widths, empty tracks and a
second aligned row. Mixed grids can share determinable widths between rows
without remote measurement requests. Intrinsic widths for arbitrary nested
components and proportional text remain outside the guarantee.

### Composed controls

VirtualWindow keeps the live children near the viewport. DrawingSurface
emits bounded shapes. PluginDataGrid, PluginCodeEditor, PluginMetricChart and
PluginBiChart compose these facilities and ordinary text, layout, input and
pointer events inside the plugin. The host receives neither chart datasets
nor a query or table model as a special widget. Exercise the source tests
with `node --test packages/plugin-sdk/experiments/react-source/*.test.mjs`
from the Electron checkout. Routing a control to a native view does not
certify parity. In particular, the editor minimap and full keyboard
coverage still need verification.

For a pinned heading or gutter, supply `stickyHeight` or `stickyWidth`
to VirtualWindow and draw the pinned content above the scroll area.
The tracks include this space, while `onWindowChange` and `scrollTo`
use data coordinates. The reported width and height exclude both pinned
content and the space occupied by scrollbars.

For an element with two scroll axes, set `min-width` and `min-height`
on `::-webkit-scrollbar-thumb` independently (0 to 512 px). A missing
minimum keeps that axis's native default. Set the background of
`::-webkit-scrollbar-corner` to a solid or transparent color to override
the track color where both gutters meet. This square does not scroll or
accept drag events. The two tracks still share one thickness.

The source build converts original sidebar tool artifacts to
`PluginAIViewArtifact` snapshots with passive Stack, Text and text nodes.
Authors can supply these snapshots directly. The host validates the view,
displays the registered tool name and actual parameters, and asks before
each action. The model receives only the remaining tool result.
Chart exports use bounded, plugin-owned drawing data. SVG and PNG reach
the original save callback without screen access. The native fixture tests
both file payloads before cancelling the save dialog.

Use `drawing().stroke(points, color, width, [on, gap])` for a dashed
two-point line. Both lengths are 1 to 1024 logical pixels. Keep at most
2048 painted segments per line and 16384 across the view. Pass an optional
final color to `fill(points, color, endColor)` or
`area(points, baseline, color, endColor)` for a vertical gradient from the
top to the bottom of the shape. From the GPUI checkout, run
`bash scripts/plugin-baseline/drawing/capture.sh` for the independent
drawing and pointer replay.

When a view reaches the segment limit, the SDK keeps subsequent lines
solid. A single line that exceeds its own limit also becomes solid.
Shortening or removing earlier paths restores dashes when space permits.
These limits apply across mounted cards, including those outside the
visible region.

Lowercase author `data-*` attributes are available through the read-only
`dataset` on refs and event targets. For example, `data-row-id` becomes
`dataset.rowId`. Values stay in the plugin. The prefixes `data-plugin-`,
`data-netcatty-` and `data-nc-` are reserved.

The preview build checks dynamic JSX data attributes on intrinsic elements
for simple reads and calls. Allowed values are null, undefined, booleans,
finite numbers and strings up to 131072 UTF-16 units. Objects are rejected
without conversion. The build report lists checked locations in `checkedData`.

One reserved hint is available to workspace authors. Set
`data-plugin-chrome="full-bleed"` on a top-level `main`, `div`, `section` or
`article` (or its direct child of one of these types). When focus is on
the shell, this allows the active visible workspace to receive Cmd/Ctrl+K
and Cmd/Ctrl+S. A host dialog or a focused host field takes precedence.
Nested content and popovers cannot opt the page in. This hint does not
register arbitrary keys or become part of the author's `dataset`.

For a single line of drawing text, `textRotationDeg` turns the baseline
clockwise about its alignment anchor. Angles range from -180 to 180. Use
`noWrap` with plain text children. The preview limits rotated labels to
128 characters each and 4096 characters across a view. Labels use the bundled
regular and fallback faces. Missing glyphs and complex scripts still require
visual verification. SVG and PNG use the same anchors as the visible labels.
When other mounted labels use up the available characters, the SDK keeps
the text horizontal. For a centered, passive, fixed-pitch caption with
a background and border, the entire caption switches orientation together.
Releasing or shortening other labels can restore its rotation. This rule
does not change export data.

### Labels and menus

Use `word-break: break-all` for narrow labels with long tokens. A line
can break between grapheme clusters, including in a fixed-pitch label.
Combining this with preserved line breaks still needs separate review.
On a button, `aria-haspopup` identifies a menu, listbox, tree, grid or
dialog. Use `aria-expanded` to expose whether it is open. The plugin
still handles opening, dismissal and focus.

Use `role="status"` for a short, polite announcement. The native status
uses an explicit accessible name or up to 512 characters of plain content.
It does not read input values. Keep decorative wrappers separate from
interactive controls. A nested `aria-hidden="false"` cannot make a child
visible to accessibility inside an already hidden group. Complex subtrees
still require inspection.

### Copy from a view

A direct `navigator.clipboard.writeText(text)` during a view event uses the
existing plugin clipboard service. The view does not expose a browser
`navigator`, a clipboard reader, or a way to grant access. A missing service,
closed view or rejected write rejects the promise. Calls after an asynchronous
boundary should use the plugin context explicitly.

For a result grid, a supplied `onCellCopy` owns the entire operation. Without
that callback, Cmd/Ctrl+C can request a write for the active cell or visible
columns of selected rows. No retry occurs on refusal. The native service
enforces its byte limit, and the SDK also bounds construction of implicit
copy text. Editor selections continue to use the normal input path.
