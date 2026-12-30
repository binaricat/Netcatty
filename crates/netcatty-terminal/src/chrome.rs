//! Terminal pane chrome:
//! - `TerminalHostInfoTopbar`: 28px translucent header (drag grip, status dot, title,
//!   inline CPU/Mem/Disk/Net stats hidden < 760px, reconnect/disconnect, customizable toolbar)
//! - Collapsible top-right floating circular speed-dial pill (`28px` `rounded-full`)
//! - Inline `TerminalSearchBar` (query, no-results status, previous/next)
//! - Docked `TerminalComposeBar` (multi-line draft, history nav, CWD & Git chips, workspace/global broadcast)
//! - `TerminalDisconnectedNotice` (28px non-blocking bottom status bar)
//! - Interactive modal overlays: HostKeyVerify, Password, Passphrase, KeyboardInteractive (+ TOTP),
//!   FIDO2 Touch, and MultilinePasteConfirm

mod snippet_strip;
mod compose_hover;
mod input_placeholder;
mod connection_track;
pub(crate) mod compose_picker;
pub(crate) use compose_picker::FocusBranchDelete;
pub(crate) mod directory_picker;
mod compose_menu;
mod compose_palette;
mod server_stats;
pub use server_stats::*;
use compose_palette::ComposePalette;
pub use compose_menu::{ComposeEdit, ComposeMenuAnchor};
use gpui_kit::prelude::FluentBuilder as _;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::{A11yDisabledExt, TestSupportExt};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::Icon;
use gpui_kit::{
    deferred, div, ease_in_out, percentage, px, relative, rgb, white, Animation,
    AnimationExt as _, AnyElement, App, Div, Entity, FontWeight, Hsla, InteractiveElement,
    IntoElement, ParentElement, Pixels, Point, SharedString, StatefulInteractiveElement, Styled, Transformation, Window,
};

use crate::backend::{
    BroadcastScope, ChainProgress, FidoPromptKind, FidoRecoveryReason, HostKeyDecision,
    ServerStats, SessionStatus, TerminalAuthIdentityOption, TerminalAuthKeyOption,
    TerminalAuthMethod, TerminalConnectionStage, TerminalPrompt,
};
use crate::engine::{
    directory_display_name, fido_has_pin_and_touch, fido_is_error_prompt,
    filter_compose_bar_snippets, filter_directories, first_password_prompt_index,
    format_directory_chip_label, keyboard_interactive_field_label, keyboard_interactive_guidance,
    visible_totp_fill_placements, ComposeState, HostInfoBarTitleMode, KeywordHighlightRule,
    SearchState, TotpFillPlacement,
};
use crate::themes::{hex_rgb, parse_hex_hsla, TerminalChromeColors};


mod companion_desktop;
mod compose_bar;
mod connection_dialog;
mod connection_dialog_auth;
mod connection_helpers;
mod context_menus;
mod recording_indicator;
mod toolbar_menu;
pub use companion_desktop::{
    render_ssh_companion_desktop_actions, visible_companion_desktop_protocols,
    CompanionDesktopActionsProps, CompanionDesktopProtocol,
};
pub use recording_indicator::{
    render_script_recording_indicator, ScriptRecordingBarAction, ScriptRecordingBarState,
    SubmittedLineRecorder,
};
pub use toolbar_menu::render_topbar_context_menu;
mod highlight_popover;
mod osc_modals;
mod overflow_and_search;
mod prompt_modal;
mod paste_confirm;
mod toolbar_layout;
mod toolbar_types;
mod topbar_render;

pub use compose_bar::{format_git_changes_chip_label, render_compose_bar, render_compose_popover};
pub use crate::distro_avatar::{
    lookup_distro as lookup_terminal_distro, DistroSpec as TerminalDistroSpec,
    DISTRO_SPECS as TERMINAL_DISTRO_SPECS,
};
use crate::distro_avatar::{
    render_host_distro_badge_with_override, AvatarSize, HostAvatarOverride,
};
pub use connection_dialog::render_connection_dialog;
pub use connection_helpers::{
    connection_stepper_segment_widths, connection_stepper_segment_widths_from_progress,
    format_connection_address_line, render_disconnected_notice, render_terminal_distro_avatar,
    resolve_chain_progress_address_line, AuthDialogUiProps,
};
pub use context_menus::{
    render_selection_ai_overlay, render_terminal_context_menu, render_host_info_context_menu,
    CanvasMenuAction, CanvasMenuState, WorkspacePaneClose,
};
pub use highlight_popover::{render_keyword_color_picker, render_keyword_highlight_popover};
pub(crate) use osc_modals::osc7_setup_modal;
pub use osc_modals::{
    render_osc52_read_prompt_modal, render_osc7337_confirm_modal, render_osc7_setup_modal,
    render_osc8_link_confirm_modal, OSC7_SETUP_TARGETS,
};
pub use overflow_and_search::{
    render_search_bar, render_toolbar_overflow_popover, SessionLogAction,
};
pub use prompt_modal::render_prompt_modal;
pub use toolbar_types::{
    resolve_host_info_bar_labels, resolve_toolbar_encoding_label,
    should_show_inline_server_stats, toolbar_encoding_options, toolbar_is_item_available,
    toolbar_is_item_disabled, toolbar_item_available_for_host, toolbar_supports_encoding,
    ComposePopoverKind, OverflowSubmenuKind, TerminalChromeAction, TerminalToolbarItem,
    TerminalToolbarLayout, DISCONNECTED_NOTICE_HEIGHT, HIGHLIGHT_COLOR_SWATCHES,
    SERVER_STATS_HIDE_WIDTH, TERMINAL_COMPACT_PILL_HEIGHT, TERMINAL_ENCODING_CHOICES,
    TERMINAL_TOOLBAR_ENCODING_CHOICES, TERMINAL_TOPBAR_HEIGHT,
};
pub use topbar_render::{render_terminal_topbar, toolbar_item_icon, toolbar_item_label};

#[allow(unused_imports)]
pub(crate) use compose_bar::{render_compose_bar_localized, render_compose_popover_localized};

#[allow(unused_imports)]
use self::{
    compose_bar::*,
    connection_dialog_auth::*,
    connection_helpers::*,
    context_menus::*,
    osc_modals::*,
    overflow_and_search::*,
    topbar_render::*,
};

#[cfg(test)]
mod git_change_label_tests {
    #[::core::prelude::v1::test]
    fn changes_labels_match_the_original_for_all_supported_languages() {
        let cases:Vec<(String,usize,usize,usize,String)>=serde_json::from_str(include_str!("chrome/official-git-change-labels.json")).unwrap();
        for (locale,files,added,deleted,expected) in cases {
            assert_eq!(super::localized_git_changes(netcatty_ui::i18n::Messages::for_locale(&locale),files,added,deleted),expected,"{locale} {files}");
        }
    }
}
