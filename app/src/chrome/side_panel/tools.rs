//! Built-in side panel renderers. Notes share the vault editor.
//! - SFTP Quick Panel (`SftpSidePanel.tsx`)
//! - Host Browser (`HostBrowserSidePanel.tsx`)
//! - Scripts / Snippets (`ScriptsSidePanel.tsx`)
//! - Command History (`HistorySidePanel.tsx`)
//! - Theme & Font Live Preview (`ThemeSidePanel.tsx`)

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_ui::i18n::Messages;
use netcatty_ui::button::{NcButton, NcButtonSize, NcButtonVariant};
use netcatty_forms::{NcInput, NcInputSize};
use netcatty_ui::tokens::RADIUS_MD;

use crate::chrome::protocol_visuals::{EMERALD_500, ROSE_500, SKY_500};
use crate::chrome::side_panel::ai_chat::SidePanelDispatcher;
use crate::chrome::side_panel::state::{
    HistoryEntry, HistoryScope, HistoryPanelState, HostBrowserPanelState, BrowserRouteStatus, ScriptRunStatus,
    ScriptsNewItemMode, ScriptsPanelState, ScriptsTab, SftpPanelState, SidePanelAction,
    ThemeFontPanelState, format_script_run_duration,
};
use crate::theme::{NetcattyTokens, MONO_FONT_FAMILY};
use crate::ui_bridge::{UiInputRegistry, to_ui_tokens};

pub(crate) const BROWSER_SITE_GLYPH_KEY:&str="sp.browser.site_glyph";
mod bookmark_icons;
mod browser_downloads;
use bookmark_icons::bookmark_icon_controls;


mod sftp_and_helpers;
mod browser_view;
mod scripts_creator;
mod scripts_view;
mod history_panel;
mod history_theme_notes;

pub(crate) use sftp_and_helpers::{
    BROWSER_BM_GLYPH_KEY, BROWSER_BM_TITLE_KEY, BROWSER_BM_URL_KEY, render_sftp_open_state, render_sftp_panel, SftpWorkspaceHost,
};
pub use browser_view::render_host_browser_panel;
pub use scripts_view::render_scripts_panel;
pub use history_panel::render_history_panel;
#[allow(unused_imports)]
use self::{
    browser_view::*, history_panel::*, history_theme_notes::*, scripts_creator::*, scripts_view::*, sftp_and_helpers::*,
};

#[cfg(test)]
#[path = "tools/tools_tests.rs"]
mod tools_tests;
