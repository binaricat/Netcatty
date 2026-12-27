//! Official Vault homepage view (`VaultView.tsx` + `VaultViewLayout.tsx` + `VaultPageHeader.tsx`).
//!
//! Layout:
//! - Left `VaultNavSidebar` (`208px` default, `56px` collapsed) on `tokens.secondary`
//! - Right stage (`pr-2 pb-2`) wrapping the main `vault-surface` (`bg-background border-border/60`):
//!   - Main area: `VaultPageHeader` + optional multi-select bar + `VaultHostListSection`
//!   - Optional inline aside panel (`HostDetailsPanel` 420px or `LocalShellHostDetailsPanel` 380px)
//!   - Floating dropdown menus (View Mode, Tag Filter, Sort, New Host) & modal placeholders

pub mod aside;
pub mod host_collection;
mod grid_motion;
pub mod host_drag;
pub mod host_viewport;
mod marquee;
pub mod host_icon;
pub(crate) mod host_picker;
pub mod keychain;
pub mod known_hosts;
pub mod logs;
pub mod notes;
pub mod port_forwarding;
pub mod proxies;
pub mod sidebar;
pub mod snippets;
pub mod subpages;
pub(crate) mod import_dialog;
pub mod tag_filter;

use crate::runtime::vault_runtime::ManagedSshSource;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_forms::NcInputSize;
use netcatty_ui::prelude::{
    NcButton, NcButtonSize, NcButtonVariant, NcCheckbox, NcDialog, RADIUS_SM,
};

use crate::chrome::protocol_visuals::{
    AMBER_500, BLUE_500, EMERALD_500, SKY_500, TEAL_500, VIOLET_500, render_protocol_icon,
    render_tinted_icon_well,
};
use crate::chrome::vault::aside::{
    HostAsideInteractiveState, HostAsideSubPanel, HostAsideView, LocalShellAsideView,
    SshKeyPickerItem, render_group_details_aside, render_host_details_aside,
    render_local_shell_aside, render_serial_host_aside, render_vault_modal,
};
use crate::chrome::vault::host_collection::{
    HostCardMeta, compute_grid_columns, render_vault_host_collection,
};
use crate::chrome::vault::host_icon::HostIconPickerAction;
use crate::chrome::vault::keychain::render_keychain_view;
use crate::chrome::vault::known_hosts::render_known_hosts_view;
use crate::chrome::vault::logs::render_connection_logs_view;
use crate::chrome::vault::notes::render_notes_view;
use crate::chrome::vault::port_forwarding::render_port_forwarding_view;
use crate::chrome::vault::proxies::render_proxies_view;
use crate::chrome::vault::sidebar::render_vault_nav_sidebar;
use crate::chrome::vault::snippets::render_snippets_view;
use crate::chrome::vault::subpages::{VaultSubpageAction, VaultSubpagesState};
use crate::model::{
    HostEntry, HostGroup, HostProtocol, VaultNavSection,
    VaultSortMode, VaultViewMode,
};
use crate::theme::NetcattyTokens;
use crate::ui_bridge::{
    NcRegisteredInput, ResizeLayoutGlobal, ResizeTarget, UiInputRegistry,
    to_ui_tokens,
};

// ---------------------------------------------------------------------------
// Quick-Connect Parser (`domain/quickConnect.ts`)
// ---------------------------------------------------------------------------

pub use netcatty_quick_connect::{
    QuickConnectProtocol, QuickConnectTarget, is_quick_connect_input, is_switcher_quick_connect_input,
    parse_quick_connect_input_with_warnings,
};


mod overlay_state;
mod body;
mod toolbar;
mod dialogs;

pub use overlay_state::*;
pub use body::render_vault_view;
pub(crate) use body::{render_host_editor_panel, sync_host_editor_catalog, visible_inline_host_editor_width};
pub(crate) use dialogs::render_delete_group_dialog;
#[allow(unused_imports)]
use self::{body::*, dialogs::*, overlay_state::*, toolbar::*};

#[cfg(test)]
#[path = "vault_mod_tests.rs"]
mod vault_mod_tests;

/// Electron uses String.trim() for host filtering and the temporary tree key.
/// Leave the raw field untouched for the toolbar and quick connect.
pub(crate) fn host_filter_query(value: &str) -> &str {
    value.trim_matches(|c: char| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}'))
}
