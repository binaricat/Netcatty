# Changelog

All notable changes to this crate are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the crate uses
[Semantic Versioning](https://semver.org/). Design decisions (D1-D22) are in
[`docs/design.md`](docs/design.md).

## [Unreleased]

## [0.5.1]

### Fixed
- When Markdown is pasted as blocks at the end of a draft and ends in a block
  quote or other container, typing continues in a root-level paragraph without
  changing where the blocks are inserted. One undo removes the paste.

## [0.5.0] - 2026-12-01

### Changed
- **Breaking:** require gpui-kit 0.12 (was 0.11) for normal use and test
  support. Apps must upgrade gpui-kit to 0.12 together with this release;
  the editor's own public API is unchanged.
- **Breaking for builds that disable default features:** select `gpui-pre`
  or `gpui-fast` explicitly unless the app already selects a backend through
  `gpui-kit`. Upstream GPUI (`gpui-pre`) remains the default.
- To build only GPUI Fast on desktop, set `default-features = false` on the
  editor and any direct `gpui-kit` dependency, then enable the editor's
  `gpui-fast` feature. Add `syntect` or `tree-sitter` for syntax highlighting.

### Fixed
- When importing Markdown, soft line breaks between Chinese or Japanese
  characters in the same text run no longer introduce a space. Hard line
  breaks are unchanged.

## [0.4.1] - 2026-11-25

### Added
- An opt-in `image_source` builder on both base and themed `BlockEditor`
  lets hosts resolve chapter-relative or app-managed image URIs. Without an
  override, the editor uses the default loader; `ImagePolicy::Placeholder`
  is unchanged and bypasses the resolver
  ([#7](https://github.com/wabzqem/gpui-kit-markdown-editor/issues/7)).

## [0.4.0] - 2026-11-25

### Changed
- **Breaking:** require gpui-kit 0.11 (was 0.10) for normal use and test
  support. Apps must upgrade gpui-kit to 0.11 together with this release;
  the editor's own public API is unchanged.
- The editor's `gpui-fast` feature still enables `gpui-kit/gpui-fast`, but is
  no longer required when that feature is already enabled on gpui-kit.

### Fixed
- In paragraphs with inline code, closing punctuation and following spaces
  stay with a word or code span that fills the line instead of wrapping
  onto the next line (longbridge/gpui-kit#4087).

## [0.3.1] - 2026-11-18

### Added
- `gpui-fast` feature for apps that build gpui-kit 0.10 on GPUI Fast
  (`gpui-kit/gpui-fast`). It enables gpui-kit's `gpui-fast` and drops the
  editor's own `IntoElement` impls, which GPUI Fast provides for every
  element. Without it the editor failed to compile with E0119 (conflicting
  implementations of `IntoElement`). Enabling `gpui-fast` on gpui-kit but
  not on the editor now fails with an error naming the missing feature.

### Fixed
- Block culling starts after the first frame on GPUI Fast. That frame lays
  out every block; the editor now asks for a follow-up frame instead of
  relying on upstream GPUI re-rendering each frame, which GPUI Fast does not
  do for an unchanged window.

## [0.3.0] - 2026-11-17

### Changed
- **Breaking:** require gpui-kit 0.10 (was 0.9) for normal use and test
  support. gpui-kit 0.x minor releases are semver-incompatible, so apps must
  upgrade gpui-kit to 0.10 together with this release; the editor's own
  public API is unchanged.
- Runs of spaces in loaded Markdown text fold to one space, following
  gpui-kit 0.10's parser, which now folds white space the way HTML draws it
  (longbridge/gpui-kit#3949). Inline code keeps its spaces. Spaces typed in
  the editor are kept until the document is reloaded from Markdown.

### Fixed
- Carets, clicks, column grips and hover in centred and right-aligned table
  columns follow gpui-kit 0.10's new aligned-cell layout (the cell's content
  box is aligned rather than its text), including columns whose cells are all
  empty.

## [0.2.0] - 2026-11-08

### Added
- Optional formatting toolbar, off by default: `component::BlockEditor::toolbar(true)`
  or `EditorToolbar`. It has a fixed-width paragraph-style dropdown, Bold /
  Italic / Strikethrough / Inline code toggles, a Quote toggle, list indent /
  outdent buttons and an Insert menu (Table, Code block, Horizontal rule,
  lists). Icons are bundled Lucide SVGs (ISC). The unbound `ToggleToolbar`
  action and `BlockEditorState::set_toolbar_hidden` hide it.
- `EditorCommand::ToggleBlockquote` and
  `BlockEditorModel::{in_blockquote, can_indent, can_outdent}`.

### Changed
- Inline mark input rules (`code`, *italic*, **bold**, ~~strike~~) also fire
  when the closing delimiter is typed first and the opening one is typed in
  front of the text afterwards; the caret stays before the new span.
- The whole-table select / drag handle is now a small square with a grid
  glyph at the table's outer top-left corner, separate from the row and
  column grips; a table's left edge no longer selects the whole table.

### Fixed
- `SetBlockKind(Paragraph | Heading)` (and Normal text, Cmd/Ctrl+Alt+0) now
  turns a code block back into text, one block per line, instead of doing
  nothing.

## [0.1.3] - 2026-11-07

### Changed
- Require gpui-kit 0.9 for normal use and test support, following its matching
  GPUI backend through the Kit facade without a direct GPUI dependency.
  The public editor API and behavior are unchanged.
- Use the renamed `on_scroll` handler in the story example, preserving pane
  scroll containment without the deprecated `on_scroll_wheel` allowance.

## [0.1.2] - 2026-11-01

### Fixed
- Use GPUI through gpui-kit instead of directly pinning `gpui-pre`, so the
  editor follows compatible gpui-kit 0.8 updates without a new release.
  Test support also comes through gpui-kit.

## [0.1.1] - 2026-10-27

### Fixed
- Pasted URLs keep their exact text in the Markdown source. Bare `http(s)://`
  URLs are written as is, instead of with a backslash before every `_` and
  `&`, which broke them for hosts that send the source on (such as a chat
  composer). A URL that runs into other text is written as `<url>`.
- A link whose text is its own URL is written as an autolink, `<url>`.
- Literal text and link destinations escape less: an underscore between
  letters or digits (`snake_case`) and an `&` that does not start a character
  reference are written without a backslash. Text still parses back to the
  same content.

## [0.1.0] - 2026-10-21

First release. A block-based WYSIWYG Markdown editor for GPUI, rendered
through gpui-kit 0.8's editor host API (`BlockNode` trees in, leaf geometry
out). The library is `markdown_editor`.

### Model and history
- Block tree with process-unique, never-reused block ids, parent links and an
  order index (D1, D4); text, code (`Plain`) and atom leaves.
- Edits are invertible steps grouped into transactions; `EditorCommand`s run
  as one undo step each.
- Undo with intent-based coalescing (typing, Backspace, Delete, word deletes)
  and explicit boundaries on caret moves and blur (D11).
- Selections: text ranges, whole blocks (`BlockSelection::Blocks`) and table
  cell rectangles (`BlockSelection::Cells`).

### Markdown
- Import and lossless-in-meaning export of CommonMark/GFM: headings,
  paragraphs, bullet, ordered and task lists, quotes, fenced code, tables
  with column alignment, images and other inline atoms, links, and marks
  (bold, italic, strikethrough, underline, inline code, highlight as `<mark>`)
  (D5).
- Markdown the model does not represent stays literal and is escaped on save
  (D15).
- Input rules as a registry with Markdown defaults: `# `, `- `, `1. `,
  `[ ] `, `> `, code fences, and inline `` `x` ``, `**x**`, `*x*`, `~~x~~`,
  each its own undo step (D13).
- Mark boundary behaviour: bold, italic, strikethrough, underline and
  highlight extend at their trailing edge; links and inline code do not (D6).
- Public mark API: `MarkKind`, `MarkSet`, `MarkChange` (D12).

### Editing
- Code blocks edited in place, syntax highlighted (`syntect` by default,
  `tree-sitter` optional) (D7).
- Links and tasks: Cmd/Ctrl+K asks the host to edit the link
  (`EditLinkRequested`, then `set_link`), hovering reports the URL,
  Cmd/Ctrl+click emits `LinkClicked` (the editor never opens a browser), and
  task checkboxes toggle on click (D14).
- Leaving containers works like leaving an empty list item: Enter on an empty
  quote paragraph leaves or splits the quote, Backspace at a quote's start
  lifts the paragraph out, and an empty trailing paragraph in a list item
  becomes an item of its own; one undo step each (D16).
- Headings: Backspace at the start, emptying, or Enter in an empty heading
  gives a paragraph; Cmd/Ctrl+Alt+0 makes any block (or every selected block)
  normal text (D19).
- Tables without buttons: hover grips above columns and beside rows open a
  menu (insert, delete, column alignment); Cmd/Ctrl+Alt+arrows insert
  columns and rows, Cmd/Ctrl+Alt+Backspace deletes; caret, clicks and grips
  follow cell alignment (D20).
- Platform text-editing keys: Option/Ctrl+Backspace and Delete delete words;
  on macOS Cmd+Backspace/Delete delete to the visual line edge, Ctrl+K,
  Ctrl+A/E, Ctrl+D/H, Cmd+Left/Right; Option+Up/Down (macOS) and Ctrl+Up/Down
  (elsewhere) move by paragraph. Deletes stay inside table cells and code
  lines; word deletes coalesce only with each other (D21).
- Drag to reorder tables and code blocks by their edge handle, with a drop
  indicator; one undo step (D22).

### Clipboard
- Copy writes inline marks as Markdown, tagged so the editor's own paste
  parses it; external text uses a conservative import; Cmd/Ctrl+Shift+V pastes
  plain text (D17).
- Copying across several blocks keeps the whole structure (headings, lists,
  quotes, code, tables); a cell rectangle copies as a Markdown table of just
  those cells (D18).

### Rendering, host and platform
- Direct model-to-`BlockNode` projection with a per-node revision cache,
  light culling of off-screen units, and deterministic per-frame counters
  tested in CI (D3, D9).
- IME composition with underline, one undo step per composition.
- Accessibility: multiline text input role with a lazily built value (D8).
- Host contract: owner-supplied scroll handle, submit policy for composers,
  clipboard policy, `BlockEditorEvent`s, and `BlockEditorStyle` overrides
  (see `docs/host-contract.md`).
- Naming: `BlockEditorState` / `BlockEditor`, `BlockPosition` /
  `BlockSelection` (D10). Developed as a gpui-kit spike behind a feature
  flag (D2) and extracted into this crate.

### Known limitations
- macOS-only key bindings are not exercised in CI (Linux); see
  `docs/macos-test-checklist.md`.
- Tables and code blocks nested in lists or quotes cannot be dragged.
- Linux desktops may take Ctrl+Alt+arrows; the table menu covers those actions.
