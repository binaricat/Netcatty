//! Top tab bar (`TopTabs.tsx` / `TopTabItems.tsx` / `TopTabsQuickControls.tsx`).
//!
//! Exact height: 36px (`h-9`). Tabs and utility buttons are 28px (`h-7`) and
//! bottom-aligned (`items-end`) inside the bar. Controls and chrome stay angular
//! (`rounded_none`, radius 0) for Linux parity, while host/distro avatars use
//! `DistroAvatar` rounded rects (`rounded-[4px]` on `16x16` badges).
//!
//! Matches official `RootTopTab` behavior:
//! - When on a root tab (`vault` or `sftp`), `Vaults` and `SFTP` show full labels
//!   (`px-3 gap-2`) and the terminal host-tree toggle + alignment gutter are hidden.
//!   `Vaults` keeps its official flat active state (no active bg fill, bright label/icon).
//! - When on a session/work tab, `Vaults` and `SFTP` collapse to compact `30px`
//!   icon-only buttons and the `Menu` host-tree toggle + `120px` alignment gutter appear.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

pub mod shortcuts;
pub mod scroll;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::chrome::distro_avatar::{AvatarSize, HostAvatarOverride, render_host_distro_badge_with_override};
use crate::chrome::overlays::TopBarPopover;
use crate::chrome::protocol_visuals::{AMBER_400, EMERALD_400, ROSE_500};
use crate::model::{
    HOST_TREE_DEFAULT_WIDTH, SFTP_TAB_ID, SessionStatus, TOP_TABS_HEIGHT, TOP_TABS_LEFT_PADDING,
    TOP_TABS_MAC_LEFT_PADDING, TOP_TAB_HEIGHT, TOP_TAB_MAX_WIDTH, TOP_TAB_MIN_WIDTH, VAULT_TAB_ID,
    WorkTabItem, WorkTabKind,
};
use crate::theme::NetcattyTokens;
use super::shell_icon::ShellIcon;


use crate::ui_bridge::ResizeLayoutGlobal;

mod types_and_layout;
mod strip_render;
mod tab_items;
mod motion;

pub use types_and_layout::*;
pub use strip_render::render_top_tabs;
#[allow(unused_imports)]
use self::{strip_render::*, tab_items::*, types_and_layout::*};

#[cfg(test)]
#[path = "top_tabs/top_tabs_tests.rs"]
mod top_tabs_tests;
