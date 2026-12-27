//! Bridge between `app`'s live `NetcattyTokens` / GPUI runtime and the shared
//! `netcatty-ui` design-system primitives (`UiTokens`, `UiInputRegistry`, and
//! `ResizeLayoutGlobal` root-window drag-resize coordination).
//!
//! Input state mapping in `gpui-kit 0.12`:
//! - Single-line inputs: `InputState` + `NcInput` (`ensure`, `ensure_masked`, `NcRegisteredInput`)
//! - True multi-line textareas (preserves `\n`!): `TextareaState` + `Textarea`
//!   (`ensure_textarea`, `NcRegisteredTextarea`)
//! - Monaco-grade code editors (Tree-sitter highlighting, line numbers, folding, find/replace):
//!   `EditorState` + `Editor` (`ensure_code_editor`, `NcRegisteredCodeEditor`)

use std::collections::HashMap;

mod window_state;
pub(crate) use window_state::WindowState;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{
    Editor, EditorState, InputEvent, InputState, TabSize, Textarea, TextareaState,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_forms::{NcInput, NcInputSize};
use netcatty_ui::prelude::{MONO_FONT_FAMILY, RADIUS_MD, UiTokens};

use crate::model::{
    HOST_TREE_DEFAULT_WIDTH, VAULT_HOST_ASIDE_WIDTH, VAULT_SIDEBAR_DEFAULT_WIDTH,
};
use crate::theme::{NetcattyTokens, ResolvedThemeMode};


mod tokens_and_inputs;
mod widgets_and_resize;

pub use tokens_and_inputs::*;
pub use widgets_and_resize::*;
#[allow(unused_imports)]
use self::{tokens_and_inputs::*, widgets_and_resize::*};

#[cfg(test)]
#[path = "ui_bridge_tests.rs"]
mod ui_bridge_tests;


/// GPUI keeps the focused editor alive until the registry is queried again.
pub(crate) fn release_removed_input(focus:FocusHandle, window:&mut Window, cx:&mut App) {
    use gpui_kit::component::WindowExt as _;
    // The current frame may already have queued a return to the opener.
    // Let that happen before blurring an otherwise orphaned focus handle.
    window.defer(cx, move |window, cx| {
        if focus.is_focused(window) && !focus.is_rendered(window) {
            window.blur(cx);
        }
        if window.root::<gpui_kit::base::Root>().flatten().is_some() {
            let _ = window.focused_input(cx);
        }
    });
}
