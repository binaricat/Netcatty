//! Terminal theme, font, and custom theme tabs from `components/terminal/ThemeSidePanel.tsx`.

#![allow(dead_code)]

use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
    rc::Rc,
    sync::OnceLock,
};

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_domain::appearance::{
    is_follow_app_terminal_theme_id, is_ui_match_terminal_theme_id, parse_itermcolors,
    TerminalTheme as DomainTerminalTheme, MAX_FONT_SIZE, MIN_FONT_SIZE,
};
use netcatty_terminal::themes::{
    all_themes, user_visible_themes, TerminalTheme as RendererTerminalTheme,
};

use crate::theme::theme_list::{
    builtin_theme_ref_by_id, render_theme_swatch_colors, swatch_colors_for_theme, SwatchColors,
};
use crate::theme::{
    domain_to_renderer_theme, render_custom_theme_modal, renderer_to_domain_theme,
    AppearanceStoreHandle, CustomThemeModalAction, CustomThemeModalState, NetcattyTokens,
};


mod state;
mod list_content;
mod render;

pub use state::*;
pub use render::render_theme_side_panel;
#[allow(unused_imports)]
use self::{list_content::*, render::*, state::*};

#[cfg(test)]
#[path = "theme_panel_tests.rs"]
mod theme_panel_tests;
