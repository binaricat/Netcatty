//! Shared Netcatty design system on `gpui-kit 0.12`.

#![deny(warnings)]

pub use markdown_editor;

pub mod i18n;
pub mod image_sampling;
pub mod agent_icon;
pub mod button;
pub mod card;
pub mod chrome_sizing;
pub mod clipboard;
pub mod controls;
pub mod hover;
pub mod input;
pub mod overlay;
pub mod preview;
pub mod protocol_visuals;
pub mod shell_icon;
pub mod tokens;
pub mod vault;
pub mod virtual_list;

/// Register key bindings for the block-based WYSIWYG Markdown editor (`gpui-kit-markdown-editor`).
///
/// Call once at application startup, immediately after `gpui_kit::init(cx)`.
pub fn init_markdown_editor(cx: &mut gpui_kit::App) {
    markdown_editor::init(cx);
}

pub mod prelude {
    pub use crate::button::*;
    pub use crate::card::*;
    pub use crate::controls::*;
    pub use crate::input::*;
    pub use crate::overlay::*;
    pub use crate::tokens::*;
    pub use crate::vault::*;
    pub use crate::virtual_list::*;
}
