# gpui-kit-markdown-editor

A block-based WYSIWYG Markdown editor for [GPUI](https://www.gpui.rs), built on
[gpui-kit](https://github.com/longbridge/gpui-kit)'s public editor host API
(`gpui_kit::base::text::editor_host`). It edits real Markdown: paragraphs,
headings, nested lists, task lists, block quotes, fenced code blocks, tables,
links, and bold/italic/strike/inline-code marks. It has cross-block selection,
IME, undo/redo, input rules (`# `, `- `, ```` ``` ````), copy/paste as Markdown,
and culling of off-screen blocks.

<img width="880" height="846" alt="image" src="https://github.com/user-attachments/assets/6ad93024-a81e-4df3-b2b4-df141f915dca" />


## Usage

```toml
[dependencies]
gpui-kit = "0.12"
gpui-kit-markdown-editor = "0.5.0"
```

The library is imported as `markdown_editor`. The editor uses GPUI through
gpui-kit, without a direct `gpui-pre` pin, so compatible gpui-kit updates
can select their matching GPUI version.

```rust
use gpui_kit::*;
use markdown_editor::{BlockEditor, BlockEditorEvent, BlockEditorState};

struct Notes {
    editor: Entity<BlockEditorState>,
    scroll: ScrollHandle,
}

impl Notes {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let scroll = ScrollHandle::new();
        let editor = cx.new(|cx| {
            let mut state =
                BlockEditorState::new(window, cx).with_source("# Hello\n\nType **here**.");
            // Optional: keep the caret in view inside your scroll container.
            state.set_scroll_handle(scroll.clone());
            state
        });
        cx.subscribe(&editor, |_, editor, event: &BlockEditorEvent, cx| {
            if let BlockEditorEvent::Changed { .. } = event {
                let _markdown = editor.read(cx).source();
            }
        })
        .detach();
        Self { editor, scroll }
    }
}

impl Render for Notes {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("notes")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            // `min_h_full` makes the whole window clickable, not only the text.
            .child(BlockEditor::new(&self.editor).min_h_full().p_4())
    }
}

fn main() {
    gpui_kit::application().run(|cx| {
        gpui_kit::init(cx);
        markdown_editor::init(cx); // key bindings; call after gpui_kit::init
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| Notes::new(window, cx))
        })
        .expect("failed to open window");
    });
}
```

A themed, content-sized wrapper lives in `markdown_editor::component`.

Images load by default. Use `ImagePolicy::Placeholder` to show a placeholder
instead and never resolve URLs, decode data or read paths.

## Optional toolbar

The themed `component::BlockEditor` can show a compact formatting toolbar.
It is off by default; when off, nothing is built, so the keyboard-only UI is
unchanged.

```rust
use markdown_editor::{ToggleToolbar, component::BlockEditor};

BlockEditor::new(&editor).toolbar(true);
// Optional: let users hide/show it. Nothing is bound by default.
cx.bind_keys([KeyBinding::new("cmd-shift-t", ToggleToolbar, Some("BlockEditor"))]);
```

It holds a fixed-width paragraph-style dropdown (Normal text, Heading 1-4),
Bold / Italic / Strikethrough / Inline code toggles that show the state at the
caret, a Quote toggle and list Decrease / Increase indent buttons (enabled only
where Shift+Tab / Tab would act), and an Insert menu (Table, Code block, Horizontal rule, bulleted,
numbered and task lists). Choosing a style inside a code block turns it back
into text, one block per line. It is
built from gpui-kit's `Toolbar`, ghost `Toggle`, and `Button` +
`DropdownMenu`, so arrow keys move along it and menus keep their keyboard
behaviour. Each command returns focus to the editor with the selection intact.
To place it elsewhere (a title bar or pane header), render
`markdown_editor::EditorToolbar::new(&editor)` yourself.
`BlockEditorState::set_toolbar_hidden` / `is_toolbar_hidden` control visibility
from code. Its icons are Lucide SVGs (ISC licence, `assets/icons/LICENSE-LUCIDE`)
embedded in the crate with `Icon::data`, so no asset source is needed for
them. Try it with `cargo run --example toolbar`.

## Features and keys

Cargo features forward to gpui-kit's syntax highlighting for fenced code
blocks; gpui-kit only highlights when one is on:

| Feature | Effect |
| --- | --- |
| `syntect` (default) | About 200 languages, no syntax tree |
| `tree-sitter` | Tree-sitter highlighting (takes precedence if both are on) |

The editor defaults to upstream GPUI (`gpui-pre`) and `syntect`. To use
upstream GPUI without highlighting, disable the editor's default features
and enable `gpui-pre` explicitly.

For a GPUI Fast-only desktop build, disable defaults on both the editor
and any direct `gpui-kit` dependencies in the app. For example, with Tree-sitter:

```toml
[dependencies]
gpui-kit = { version = "0.12", default-features = false }
gpui-kit-markdown-editor = { version = "0.5.0", default-features = false, features = ["gpui-fast", "tree-sitter"] }
```

Use `syntect` instead if you prefer the lighter highlighter, or omit both
highlighting features. The editor's `gpui-fast` feature forwards to
`gpui-kit/gpui-fast`; if your app enables it directly on Kit, the editor
forward is optional. Cargo features are additive: any dependency that
still enables `gpui-pre` can bring upstream GPUI into the build.

Keys (Cmd instead of Ctrl on macOS): Enter, Backspace/Delete, arrows,
Home/End, Ctrl+Home/End (document start/end), Shift to select, Ctrl+A,
Ctrl+B/I/E (bold, italic, code), Ctrl+K (edit link), Ctrl+Alt+0 (normal
text: the block, or each selected block, becomes a paragraph; Backspace at the
start of a heading, a Backspace/Delete that empties it, and Enter in an empty
heading do the same), Ctrl+Z / Ctrl+Shift+Z
(or Ctrl+Y), Ctrl+C/X/V, Ctrl+Shift+V (plain paste), Tab/Shift+Tab (indent
list items, move between table cells), Shift+Enter (soft break, also in a
table cell). In a table (caret or cell selection): Ctrl+Alt+Left/Right insert
a column left/right, Ctrl+Alt+Up/Down insert a row above/below, and
Ctrl+Alt+Backspace deletes the selected column(s) when whole columns are
selected, otherwise the current row(s) (never the header row). Hovering a table
shows a grip above the column and left of the row; clicking it selects that
column / row and opens a menu (insert, delete, column alignment). Cmd/Ctrl-click a link emits `LinkClicked`; the editor never
opens a browser.

Drag to reorder (D22): drag a table by the small square handle at its
top-left corner, or a code block by the strip left of it (the pointer becomes
an open hand), and a line shows where it
will drop between top-level blocks. One undo step. Other blocks are not
draggable.

Text-editing keys (D21). Word deletes: Option+Backspace / Option+Delete on
macOS, Ctrl+Backspace / Ctrl+Delete elsewhere (word motion is Option+arrows /
Ctrl+arrows). macOS also has Cmd+Backspace / Cmd+Delete (delete to the start /
end of the visual line; in a code block, of the code line), Cmd+Left/Right and
Shift (visual line start / end, like Home/End), Option+Up/Down and Shift (block
start / end; Ctrl+Up/Down and Shift on Windows/Linux), and the Cocoa emacs keys Ctrl+A/E (and Shift), Ctrl+D/H (delete
forward / back) and Ctrl+K (delete to the line end; no kill ring). With a
selection, every delete key removes just the selection. At the start of a
block, word and line deletes act as Backspace (join, lift, heading to
paragraph); at its end, forward ones act as Delete. In a table cell they stay
in the cell and do nothing at its edges. A run of word deletes is one undo
step (separate from plain Backspace/Delete); a line delete is its own.

## Known limitations

- Empty paragraphs have no Markdown form and disappear on save; list
  tightness can change once on the first save, after which output is stable.
- A `BlockEditor` is as tall as its text. Give it `min_h_full()` (and padding
  on the editor, not an outer wrapper) if the whole area should be clickable.
- Accessibility exposes the document as one multi-line text input plus a node
  per laid-out top-level block; nested items, table cells and inline roles are
  not exposed, and screen-reader behaviour is unverified.
- Culling covers top-level blocks and long top-level lists; nested long lists
  and long tables are laid out in full.
- No `source_offset` mapping, no pluggable input-rule registry, and events
  carry no change summaries yet.

## Build and run

Linux needs the same system libraries as gpui-kit
(`script/install-linux.sh` in that repo). Then:

```sh
cargo run --example story
cargo test            # window tests need a display; headless: xvfb-run -a cargo test
```

Everything builds from public dependencies only.

## Design

- [`docs/design.md`](docs/design.md): the editor design.
- [`docs/host-contract.md`](docs/host-contract.md): what the editor needs from the gpui-kit host API.
- [`docs/design-notes.md`](docs/design-notes.md): implementation notes from the spike.

## History and credits

The code began as the block editor spike in gpui-kit
([#3049](https://github.com/longbridge/gpui-kit/pull/3049),
[#3566](https://github.com/longbridge/gpui-kit/pull/3566)); its commit history
is preserved in this repository.

## Licence

Apache-2.0, the same as gpui-kit. See [LICENSE-APACHE](LICENSE-APACHE).
