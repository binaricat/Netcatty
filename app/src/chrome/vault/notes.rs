//! Vault Notes subpage (`NotesManager.tsx`, `NoteToolbar.tsx`, `NoteOutline.tsx`,
//! `NoteExportMenu.tsx`, `VaultTreeRow.tsx`).
//!
//! Layout matches official Electron Netcatty 1:1:
//! - Left notes tree sidebar (`280px`) with compact `h-8` icon toolbar (Search, New Note,
//!   New Folder, Import, Export, Expand All, Collapse All, Pinned filter), collapsible search bar,
//!   expandable folder tree, and clean note rows with non-colliding pin + host-link + ellipsis slots.
//! - Right Note workspace: title header row with `NoteModeDropdown` (Live Preview / Source Mode /
//!   Reading Mode), Pin, Outline toggle, Share/Export menu, Delete; metadata pills row (amber folder
//!   pill, tags, `+ Add tag`); official `NoteToolbar` formatting strip;
//!   real GPUI Markdown block & inline renderer in Preview/Live Preview mode; monospace source view
//!   with line numbers in Source mode; optional right Table of Contents outline panel.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Instant;

use gpui_kit::EntityInputHandler as _;
use gpui_kit::assets::IconName;
use gpui_kit::base::A11yDisabledExt;
use gpui_kit::component::Icon;
use gpui_kit::component::input::{EditorState, Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_ui::markdown_editor::{
    BlockEditorEvent, BlockEditorState, BlockId, BlockKind, BlockPosition, BlockSelection,
    CapturedRange,
};
use netcatty_forms::{NcInput, NcInputSize};
use netcatty_ui::prelude::*;

use crate::chrome::protocol_visuals::{AMBER_500, EMERALD_500};
use crate::chrome::vault::known_hosts::{
    VaultBorderlessTitleInput, VaultLiveCodeEditor, VaultLiveInput, VaultLiveMarkdownEditor,
    get_block_editor_entity, get_code_editor_entity, live_input_value,
    render_popover_dismiss_backdrop, view_text_callback,
};
use crate::model::{HostEntry, HostGroup};
use crate::theme::{MONO_FONT_FAMILY, NetcattyTokens};
use crate::ui_bridge::{
    ResizeLayoutGlobal, ResizeTarget, UiInputRegistry, WindowState, resize_drag_handle,
    to_ui_tokens,
};

pub(super) mod typography;
mod font_menu;
mod reading;
pub(crate) use font_menu::cached_system_font_names;


mod canvas;
mod format_toolbar;
mod insert_dialog;
mod image_toolbar;
mod image_resize;
mod host_links;
mod markdown_ops;
mod popovers;
mod preview_and_bridge;
mod state;
pub(crate) use state::trim_note_field;
mod types;
mod view_render;
mod tree_drag;
pub use tree_drag::{DropAt, TreeItem};
mod workspace_pane;

pub use canvas::NotesSurface;
pub use netcatty_notes_core::{
    extract_note_headings, normalize_note_heading_text, parse_inline_spans,
    parse_markdown_blocks, InlineSpan, MarkdownBlock, NoteHeadingItem,
};
pub use host_links::*;
pub use markdown_ops::{wrap_markdown_syntax, MarkdownAction, WrapMarkdownResult};
pub use types::*;
pub use view_render::render_notes_view;

#[allow(unused_imports)]
pub(crate) use preview_and_bridge::accept_host_picker_selection_cb;
#[cfg(all(test, feature = "ui-tests"))]
pub(crate) use format_toolbar::{
    note_block_editor_scroll_y, note_block_editor_text_point, note_source_editor_entity,
};

#[allow(unused_imports)]
use self::{
    canvas::*,
    format_toolbar::*,
    markdown_ops::*,
    popovers::*,
    preview_and_bridge::*,
    workspace_pane::*,
};

#[cfg(test)]
#[path = "notes/notes_tests.rs"]
mod tests;

/// Let the Markdown editor handle its link binding before the global palette.
pub(crate) fn live_note_focused(window: &Window, cx: &App) -> bool {
    let owner = window.window_handle().window_id();
    WindowState::<NotesUiTransientState>::get(owner, cx)
        .and_then(|st| st.wired_block_key.as_deref())
        .filter(|key| key.ends_with(".live"))
        .and_then(|key| get_block_editor_entity(owner, key, cx))
        .is_some_and(|editor| editor.focus_handle(cx).is_focused(window))
}
