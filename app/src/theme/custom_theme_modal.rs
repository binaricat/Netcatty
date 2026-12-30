//! Verbatim GPUI port of official:
//! - `components/terminal/CustomThemeEditor.tsx`
//! - `components/terminal/CustomThemeModal.tsx`
//! - `components/terminal/ThemeCustomizeModal.tsx`
//!
//! Includes hex normalization (`#rgb` -> `#rrggbb`), `foregroundIntense` Switch toggle
//! preserving all other palette fields, live neofetch + 16-ANSI-color preview,
//! Save/Cancel revert semantics, backdrop/Esc dismissal, and toggle-on-second-click triggers.

#![allow(dead_code)]

mod fields;
pub(crate) use fields::editable_color;

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_domain::appearance::{
    is_ui_match_terminal_theme_id, parse_itermcolors, TerminalTheme as DomainTerminalTheme,
    TerminalThemeType, MAX_FONT_SIZE, MIN_FONT_SIZE,
};
use netcatty_terminal::themes::{all_themes, parse_hex_hsla, theme_by_id, user_visible_themes};
use netcatty_forms::{NcInput, NcInputSize};
use netcatty_ui::prelude::{MONO_FONT_FAMILY, Z_DIALOG};

use super::terminal_appearance::{domain_to_renderer_theme, renderer_to_domain_theme};
use super::theme_list::render_theme_swatch;
use super::NetcattyTokens;
use crate::ui_bridge::to_ui_tokens;



mod state;
mod preview_and_custom;
mod customize_modal;

pub use state::*;
pub use preview_and_custom::{CustomThemeModalAction, render_custom_theme_modal, render_terminal_theme_preview};
pub use customize_modal::{ThemeCustomizeModalAction, render_theme_customize_modal};
#[allow(unused_imports)]
use self::{customize_modal::*, preview_and_custom::*, state::*};

#[cfg(test)]
#[path = "custom_theme_modal/modal_tests.rs"]
mod modal_tests;
